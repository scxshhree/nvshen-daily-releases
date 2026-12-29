//! Real Session TCP, protected saved account/settings, original SQL gate and JSON receipts.
use super::*;
use crate::{accounts::{self,Binding,NewAccount},codec::{self,Codec,Field},holy_refine::public::Input,login::{auth::{scripted,AuthClient},directory::{Directory,IdentityMode},gateway::Discovery,lease::Lease,recovery::Recovery},transport::{Session,PREAMBLE}};
use serde_json::json;
use std::{collections::BTreeMap,path::PathBuf,sync::{Arc,Mutex},time::Duration};
use tokio::{io::{AsyncReadExt,AsyncWriteExt},net::{TcpListener,TcpStream}};
#[derive(Clone,Copy,PartialEq,Eq)]enum Fault{None,EofAfterRoll,WrongCost,SourceDrift,Reject}
fn defaults(fields:&[Field])->Value{fields.iter().map(|f|(f.name.clone(),match f.kind.as_str(){"string"=>json!(""),"array"=>json!([]),_=>json!(0)})).collect()}
fn frame(codec:&Codec,command:u16,value:Value)->Vec<u8>{codec::frame(command,&codec::encode_fields(&codec.schema.recv[&command.to_string()],&value,0).unwrap()).unwrap()}
async fn request(peer:&mut TcpStream)->Option<(u16,Value)>{let length=match peer.read_u32().await{Ok(n)=>n,Err(_)=>return None};assert!((2..=4*1024*1024).contains(&length));let mut bytes=vec![0;length as usize];if peer.read_exact(&mut bytes).await.is_err(){return None;}let command=u16::from_be_bytes([bytes[0],bytes[1]]);let codec=Codec::new(crate::PROTOCOL).unwrap();let mut used=0;let value=codec::decode_fields(&codec.schema.send[&command.to_string()],&bytes[2..],&mut used,0).unwrap();assert_eq!(used,bytes.len()-2);Some((command,value))}
fn policy()->scripted::Transport{
 let policy="https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update-policy.json";
 let mut license=reqwest::Url::parse("https://docs.qq.com/dop-api/opendoc").unwrap();license.query_pairs_mut().extend_pairs([("u",""),("id","DT0pmaG1pUVJqcmNy"),("normal","1"),("outformat","1"),("noEscape","1"),("commandsFormat","1"),("doc_chunk_version","3"),("preview_token",""),("doc_chunk_flag","1"),("callback","cb"),("xsrf","")]);
 scripted::Transport::new(vec![scripted::Response{url:policy.into(),status:200,body:include_str!("../../../../../data/published-update-policy.json").into()},scripted::Response{url:license.to_string(),status:200,body:json!({"enabled":true,"allow":[[7,"ns_300"]],"deny":[],"expire":"","unknown_policy":"reject","deny_policy":"reject"}).to_string()}])
}
fn item(count:u32,pending:bool,saved_full:bool)->Value{let mut attrs=vec![json!({"pos":1,"attr_id":101,"attr_val":if saved_full{1498}else{1}}),json!({"pos":2,"attr_id":104,"attr_val":if saved_full{18217}else{1}})];if pending{attrs.extend([json!({"pos":101,"attr_id":101,"attr_val":1498}),json!({"pos":102,"attr_id":104,"attr_val":18217})]);}json!({"id":99,"base_id":14100204,"main_attr":[],"holy_eqm_attr":attrs,"extra":[{"extra_k":10,"extra_v":count}]})}
struct Fixture{_dir:tempfile::TempDir,source:PathBuf,store:crate::settings::Store,revision:Option<String>,accounts:accounts::Store,world:Arc<Mutex<Vec<u16>>>}
impl Fixture{
 fn new(budget:u32)->Self{let dir=tempfile::tempdir().unwrap();let source=dir.path().join("legacy");std::fs::create_dir(&source).unwrap();std::fs::write(source.join("task_params.json"),b"{}").unwrap();std::fs::write(source.join("unattended.lock"),b"original").unwrap();
  let store=crate::settings::Store::new(dir.path().join("settings.protected"));let imported=store.import_folder(None,&source).unwrap();let mut care=imported.care;care["spending"]["reserve"]=json!(0);care["spending"]["categories"]["other"]=json!(1000);
  let saved=store.save_care(imported.revision.as_deref(),None,care).unwrap();let saved=store.save_holy_refine_options(saved.revision.as_deref(),Input{desired:vec![101,104],limit:1,diamonds:budget,unlimited:false}).unwrap();
  let accounts=accounts::Store::new(dir.path().join("accounts.protected"));let mut new=NewAccount::temporary("holy-fixture".into(),"synthetic-password".into(),Channel::Gjx);new.binding=Some(Binding{rid:7,server_id:"ns_300".into(),name:"Fixture".into()});accounts.add(None,new).unwrap();
  Self{_dir:dir,source,store,revision:saved.revision,accounts,world:Arc::new(Mutex::new(vec![]))}
 }
 async fn service(&self,fault:Fault,account:&str)->(LoginService,tokio::task::JoinHandle<()>){
  let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();let address=listener.local_addr().unwrap();let world=self.world.clone();let source=self.source.clone();let server=tokio::spawn(async move{
   let(mut peer,_)=listener.accept().await.unwrap();let codec=Codec::new(crate::PROTOCOL).unwrap();let mut preamble=vec![0;PREAMBLE.len()];peer.read_exact(&mut preamble).await.unwrap();assert_eq!(preamble,PREAMBLE);
   let mut role=defaults(&codec.schema.recv["10301"]);role["rid"]=json!(7);role["srv_id"]=json!("ns_300");role["name"]=json!("Fixture");role["lev"]=json!(80);peer.write_all(&frame(&codec,10301,role)).await.unwrap();
   let mut row=item(36,false,false);let mut gold=1000;let mut read_count=0;
   while let Some((command,body))=request(&mut peer).await{if command==1197{continue;}world.lock().unwrap().push(command);
    let value=match command{
     1199=>json!({"time":1794268800u32}),10300=>json!({"lev":80,"activity":0,"coin":3_000_000,"gold":gold,"red_gold":0}),
     11092=>{assert_eq!(body,json!({"partner_ids":[{"partner_id":10}]}));read_count+=1;if fault==Fault::SourceDrift&&read_count==2{std::fs::write(source.join("unattended.json"),b"{\"schema\":1,\"enabled\":false,\"roles\":{}}").unwrap();}json!({"partner_ids":[{"partner_id":10,"holy_eqm":[row.clone()]}]})},
     11094|11090=>{
      let folder=source.join("holy_refine_receipts").join(crate::legacy_giftcode::role_digest(7,"ns_300").unwrap());let pending=std::fs::read_dir(folder).unwrap().filter_map(|f|{let p=f.ok()?.path();(p.extension()?.to_str()?=="json").then(||serde_json::from_slice::<Value>(&std::fs::read(p).unwrap()).unwrap())}).filter(|v|v["status"]=="pending").count();assert_eq!(pending,1,"durable pending must precede each real wire");
      if command==11094{let db=rusqlite::Connection::open(source.join("diamond_spending.sqlite3")).unwrap();let count:i64=db.query_row("SELECT COUNT(*) FROM entries WHERE category='other' AND state='pending' AND reserved=200",[],|r|r.get(0)).unwrap();assert_eq!(count,1,"original SQL debit must precede native roll");assert_eq!(body,json!({"partner_id":10,"holy_eqm_id":99,"pos":[{"pos":1},{"pos":2}]}));if fault==Fault::EofAfterRoll{break;}if fault!=Fault::Reject{gold-=if fault==Fault::WrongCost{199}else{200};row=item(37,true,false);}}
      else{assert_eq!(body,json!({"partner_id":10,"holy_eqm_id":99,"type":1}));row=item(37,false,true);}
      json!({"result":if fault==Fault::Reject{0}else{1},"msg":""})
     },_=>panic!("unexpected holy wire {command}"),};peer.write_all(&frame(&codec,if command==10300{10302}else{command},value)).await.unwrap();
   }
  });
  let session=Session::connect(address,Arc::new(Codec::new(crate::PROTOCOL).unwrap()),&CancellationToken::new()).await.unwrap();let saved=self.accounts.snapshot().unwrap();let row=saved.accounts.iter().find(|row|row.account==account).unwrap();let selected=self.accounts.select_batch(saved.revision.as_deref(),&[row.id.clone()]).unwrap();let guard=selected.guard_for(&row.id).unwrap().unwrap();
  let leases=self._dir.path().join("leases");let a=Lease::account(&leases,account,Channel::Gjx).unwrap();let r=Lease::role(&leases,7,"ns_300").unwrap();let mut service=LoginService::with_lease_root(leases).unwrap();service.client=AuthClient::with_scripted(policy()).unwrap();let role=Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
  *service.context.lock().await=Some(Context{credentials:Credentials::new("1".into(),"code".into(),"token".into(),false).unwrap(),account:Zeroizing::new(account.into()),password:Zeroizing::new("synthetic-password".into()),channel:Channel::Gjx,account_guard:Some(guard),directory:Directory{servers:BTreeMap::new(),origin:"http://127.0.0.1".into(),salt:Zeroizing::new("salt".into()),identity_mode:IdentityMode::MappedIdentity},discovery:Discovery::scripted_role(role.clone()),session:Some(session),selected:Some(role),assets:None,activities:None,activity_details:Default::default(),generation:7,_account_lease:a,role_lease:Some(r),recovery:Recovery::default()});(service,server)
 }
}
#[tokio::test]
async fn holy_refine_public_real_tcp_roll_save_sql_debit_and_original_json_confirmed(){
 let f=Fixture::new(200);let(service,server)=f.service(Fault::None,"holy-fixture").await;let result=service.holy_refine_execute(7,&f.store,f.revision.as_deref(),10,99,item(36,false,false)).await.unwrap();service.disconnect().await;server.await.unwrap();assert!(result.success&&!result.pending,"{result:?}");assert_eq!((result.rolls,result.spent,result.receipts.len()),(1,200,2));assert!(result.history_id.is_some()&&result.history_error.is_none());
 let db=rusqlite::Connection::open(f.source.join("diamond_spending.sqlite3")).unwrap();let row:(String,i64)=db.query_row("SELECT state,spent FROM entries WHERE category='other'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();assert_eq!(row,("confirmed".into(),200));assert_eq!(f.world.lock().unwrap().iter().filter(|c|matches!(**c,11090|11094)).count(),2);
}
#[tokio::test]
async fn holy_refine_budget_cap_and_original_source_drift_stop_before_any_mutation(){for(fault,budget)in[(Fault::None,199),(Fault::SourceDrift,200)]{let f=Fixture::new(budget);let(service,server)=f.service(fault,"holy-fixture").await;let result=service.holy_refine_execute(7,&f.store,f.revision.as_deref(),10,99,item(36,false,false)).await.unwrap();service.disconnect().await;server.await.unwrap();assert_eq!(result.rolls,0);assert!(f.world.lock().unwrap().iter().all(|c|!matches!(*c,11090|11094)));}}
#[tokio::test]
async fn holy_refine_unknown_or_wrong_debit_keeps_pending_and_saved_alias_cannot_replay(){for fault in[Fault::EofAfterRoll,Fault::WrongCost,Fault::Reject]{let f=Fixture::new(200);let(service,server)=f.service(fault,"holy-fixture").await;let result=service.holy_refine_execute(7,&f.store,f.revision.as_deref(),10,99,item(36,false,false)).await.unwrap();service.disconnect().await;server.await.unwrap();assert!(!result.success&&result.pending);let before=std::fs::read(f.source.join("holy_refine_receipts").join(crate::legacy_giftcode::role_digest(7,"ns_300").unwrap()).join(&result.receipts[0])).unwrap();
 let saved=f.accounts.snapshot().unwrap();let mut alias=NewAccount::temporary("holy-alias".into(),"synthetic-password".into(),Channel::Gjx);alias.binding=Some(Binding{rid:7,server_id:"ns_300".into(),name:"Fixture".into()});f.accounts.add(saved.revision.as_deref(),alias).unwrap();f.world.lock().unwrap().clear();let(service,server)=f.service(Fault::None,"holy-alias").await;let error=service.holy_refine_execute(7,&f.store,f.revision.as_deref(),10,99,item(36,false,false)).await.unwrap_err();assert!(error.contains("待核实"));service.disconnect().await;server.await.unwrap();assert!(f.world.lock().unwrap().iter().all(|c|!matches!(*c,11090|11094)));assert_eq!(std::fs::read(f.source.join("holy_refine_receipts").join(crate::legacy_giftcode::role_digest(7,"ns_300").unwrap()).join(&result.receipts[0])).unwrap(),before);
}}
#[tokio::test(flavor="current_thread")]
async fn holy_refine_actual_final_sql_boundary_retains_changed_own_row_without_mutation_or_replay(){
 let f=Fixture::new(200);let(service,server)=f.service(Fault::None,"holy-fixture").await;let path=f.source.join("diamond_spending.sqlite3");
 let hit=std::rc::Rc::new(std::cell::Cell::new(false));let signal=hit.clone();crate::holy_refine::admission::before_sql(Box::new(move||{signal.set(true);let db=rusqlite::Connection::open(&path).unwrap();assert_eq!(db.execute("UPDATE entries SET reserved=199 WHERE category='other' AND state='pending'",[]).unwrap(),1);}));
 let result=service.holy_refine_execute(7,&f.store,f.revision.as_deref(),10,99,item(36,false,false)).await.unwrap();service.disconnect().await;server.await.unwrap();assert!(hit.get());assert!(!result.success&&result.pending);assert!(f.world.lock().unwrap().iter().all(|c|!matches!(*c,11090|11094)));
 let db=rusqlite::Connection::open(f.source.join("diamond_spending.sqlite3")).unwrap();let row:(String,i64)=db.query_row("SELECT state,reserved FROM entries WHERE category='other'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();assert_eq!(row,("pending".into(),199));
}
#[tokio::test(flavor="current_thread")]
async fn holy_refine_explicit_stop_at_final_boundary_saves_only_own_proven_not_sent(){
 let f=Fixture::new(200);let(service,server)=f.service(Fault::None,"holy-fixture").await;let service=Arc::new(service);let stop=service.clone();let hit=Arc::new(std::sync::atomic::AtomicBool::new(false));let signal=hit.clone();
 crate::holy_refine::admission::before_sql(Box::new(move||{signal.store(true,Ordering::SeqCst);stop.stop_holy_refine().unwrap();}));
 let result=service.holy_refine_execute(7,&f.store,f.revision.as_deref(),10,99,item(36,false,false)).await.unwrap();service.disconnect().await;server.await.unwrap();assert!(hit.load(Ordering::SeqCst));assert!(result.stopped&&!result.pending&&!result.success,"{result:?}");assert!(f.world.lock().unwrap().iter().all(|c|!matches!(*c,11090|11094)));
 let db=rusqlite::Connection::open(f.source.join("diamond_spending.sqlite3")).unwrap();let state:String=db.query_row("SELECT state FROM entries",[],|r|r.get(0)).unwrap();assert_eq!(state,"cancelled");
 let raw=std::fs::read(f.source.join("holy_refine_receipts").join(crate::legacy_giftcode::role_digest(7,"ns_300").unwrap()).join(&result.receipts[0])).unwrap();let value:Value=serde_json::from_slice(&raw).unwrap();assert_eq!(value["status"],"finished");assert_eq!(value["native_not_sent"],true);
}
#[tokio::test(flavor="current_thread")]
async fn holy_refine_partial_native_frame_remains_unknown_and_never_becomes_not_sent(){
 let f=Fixture::new(200);let(service,server)=f.service(Fault::None,"holy-fixture").await;let hit=Arc::new(std::sync::atomic::AtomicBool::new(false));let signal=hit.clone();crate::receipts::ordinary::partial_next(11094,Box::new(move||{signal.store(true,Ordering::SeqCst);}));
 let result=service.holy_refine_execute(7,&f.store,f.revision.as_deref(),10,99,item(36,false,false)).await.unwrap();service.disconnect().await;server.await.unwrap();assert!(hit.load(Ordering::SeqCst));assert!(result.pending&&!result.success);
 let db=rusqlite::Connection::open(f.source.join("diamond_spending.sqlite3")).unwrap();let state:String=db.query_row("SELECT state FROM entries",[],|r|r.get(0)).unwrap();assert_eq!(state,"pending");
 let raw=std::fs::read(f.source.join("holy_refine_receipts").join(crate::legacy_giftcode::role_digest(7,"ns_300").unwrap()).join(&result.receipts[0])).unwrap();let value:Value=serde_json::from_slice(&raw).unwrap();assert_eq!(value["status"],"pending");assert!(value.get("native_not_sent").is_none());
}
