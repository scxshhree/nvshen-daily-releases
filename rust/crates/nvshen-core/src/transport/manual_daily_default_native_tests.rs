use super::*;
use crate::free_rewards::Kind;
use crate::login::service::ManualDailyPhase;

const ORDER: [&str; 29] = [
    "sign", "dailygift", "7day", "yueka", "online", "mail", "friendenergy", "goldtouch",
    "date", "recruit", "tower", "stonedun", "arena", "donate", "equipmake", "guildboss",
    "endless2", "dispatch", "hangji", "fastcombat", "element", "heaven", "bossrealm",
    "feat", "actdaily", "orderact", "battlepass", "festival", "actclaim",
];
const ROLE: u32 = 7;
const SERVER: &str = "ns_300";
const SUBMISSION: u32 = 90000;

struct World {
    arena: ArenaWorld235,
    dispatch_roster: Value,
    signed_in: bool,
    daily_gift: bool,
    point_gold: bool,
    submitted: bool,
    battlepass_read: bool,
    chests: Vec<u32>,
    writes: Vec<u16>,
    commands: Vec<u16>,
}

impl World {
    fn new() -> Self {
        let mut arena = ArenaWorld235::new(0);
        arena.full_absence = true;
        arena.wallet = data(10302, json!({
            "lev":80,"activity":120,"gold":10000,"coin":90000,"energy":10000,"energy_max":30000,
        }));
        let fixture = crate::dispatch_execute::tests::Fixture::new(vec![], 0, 0, 0);
        Self {
            arena, dispatch_roster:fixture.cache[2].data.clone().unwrap(),
            signed_in:false, daily_gift:false, point_gold:false, submitted:false, battlepass_read:false,
            chests:vec![], writes:vec![], commands:vec![],
        }
    }

    fn daily(&self) -> Value {
        json!({"quest_list":crate::tasks::daily_task_ids().into_iter().map(|id| {
            json!({"id":id,"finish":if id==SUBMISSION && !self.submitted {1}else{2},
                "accept_time":NOW,"progress":[]})
        }).collect::<Vec<_>>()})
    }

    fn reply(&mut self, command: u16, request: Value, started: Instant) -> Vec<u8> {
        let now = NOW + started.elapsed().as_secs() as u32;
        let response = match command {
            1199 => json!({"time":now}),
            10300 if self.battlepass_read => return frame(10302,self.arena.wallet.clone()),
            10300 => {
                let mut frames = frame(10301, json!({
                    "rid":ROLE,"srv_id":SERVER,"name":"Fixture","lev":80,"vip_lev":1,
                    "power":1,"max_power":1000000,
                }));
                frames.extend(frame(10302, self.arena.wallet.clone()));
                return frames;
            }
            10302 => self.arena.wallet.clone(),
            10400 => self.daily(),
            10406 => {
                assert_eq!(request, json!({"id":SUBMISSION}));
                assert!(!self.submitted);
                self.submitted = true;
                self.writes.push(command);
                json!({"flag":1,"id":SUBMISSION})
            }
            14100 => json!({"day":7+u8::from(self.signed_in),"status":u8::from(self.signed_in)}),
            14101 => {
                assert!(!self.signed_in);
                self.signed_in = true;
                self.writes.push(command);
                json!({"code":1,"day":8,"status":1})
            }
            21008 => json!({"status":u8::from(self.daily_gift)}),
            21009 => {
                assert!(!self.daily_gift);
                self.daily_gift = true;
                self.writes.push(command);
                json!({"code":1})
            }
            21100 => json!({"type":0,"status_list":[{"day":1,"status":3}]}),
            16705 => json!({}),
            10926 => json!({"time":0,"list":[]}),
            10800 => json!({"mail":[]}),
            13300 => json!({"present_count":0,"draw_count":0,"draw_all":0,"friend_list":[]}),
            13311 => json!({"friend_req_list":[]}),
            23606 => json!({"ref_time":NOW,"camp_type":0,"list":[
                {"id":1,"price":0,"gain":100,"num":u8::from(self.point_gold),"max":1},
                {"id":2,"price":20,"gain":200,"num":0,"max":10},
                {"id":3,"price":50,"gain":500,"num":0,"max":10},
            ]}),
            23607 => {
                assert_eq!(request, json!({"id":1}));
                assert!(!self.point_gold);
                self.point_gold = true;
                self.arena.wallet["coin"] = json!(90100);
                self.writes.push(command);
                json!({"code":1,"id":1})
            }
            11025 => {
                let mut partner = owned(command, 42);
                partner["bid"] = json!(10512);
                json!({"sort_type":0,"num":1000,"buy_num":0,"partners":[partner]})
            }
            11027 => {
                assert_eq!(request, json!({"partner_id":10512}));
                json!({"partner_id":10512,"plot_num":0,"max_times":5})
            }
            13030 => {
                let rules = crate::stonedun::StonedunRules::bundled().unwrap();
                json!({"list":(1..=6).map(|kind|json!({"type":kind,"day_num":
                    rules.attempt_limit(kind,1,true).unwrap()})).collect::<Vec<_>>(),"pass_list":[]})
            }
            20203 => {
                let real = self.arena.had == 0;
                assert_eq!(request, json!({
                    "rid":self.arena.target_id(),"srv_id":"ns_301","is_auto":u8::from(!real),
                }));
                self.writes.push(command);
                let mut frames = frame(command,json!({"code":1}));
                frames.extend(if real {self.arena.initialization235()} else {
                    self.arena.result235(started,ArenaFault235::None,false)
                });
                return frames;
            }
            20001 if self.arena.had == 0 => {
                return self.arena.result235(started,ArenaFault235::None,true);
            }
            20005 | 20019 | 20028 | 10958 => return vec![],
            20030 | 20200 | 20201 | 20208 | 20222 | 10500 => {
                return self.arena.response(command,started,ArenaFault235::None);
            }
            10501..=10503 => json!({"volume":100,"open_times":0,"item_list":[]}),
            11000 => self.dispatch_roster.clone(),
            23800 => json!({"free_times":0,"coin_times":3,"order_list":[]}),
            23805 => json!({"flag":0}),
            13017 => json!({"hook_time":0,"list":[]}),
            13006 => json!({"fast_combat_max":5,"auto_num_max":3,"fast_combat_free_num":0}),
            25000 => json!({"day":6,"num":0,"list":(1..=5).map(|kind|
                json!({"type":kind,"group":0,"boss_id":0,"endtime":0}))
                .collect::<Vec<_>>()}),
            11211 => json!({"type":request["type"],"formation_type":11,"pos_info":[],"hallows_id":4}),
            25200 => json!({"count":0,"chapter_info":[]}),
            25219 => json!({"recruit_list":[]}),
            31000 => json!({"day":1,"num":2,"buy_num":0,"list":(1..=3).map(|id|
                json!({"id":id,"group":id,"boss_id":88800+id,"hp":0,"max_hp":100,
                    "status":3,"endtime":3600})).collect::<Vec<_>>()}),
            16400 => json!({"feat_list":[]}),
            20300 => json!({"activity_box":self.chests.iter().map(|tier|
                json!({"activity":tier})).collect::<Vec<_>>()}),
            20301 => {
                let tier = request["activity"].as_u64().unwrap() as u32;
                assert_eq!(Some(&tier), [25,50,75,100].get(self.chests.len()));
                self.chests.push(tier);
                self.writes.push(command);
                json!({"code":1,"activity":tier})
            }
            10924 => json!({"act_list":[]}),
            24952 => {
                self.battlepass_read = true;
                json!({"period":0,"cur_day":3,"end_time":NOW+3600,"lev":0,
                    "rmb_status":0,"win_count":11,"list":[]})
            }
            29331 => json!({"group_id":0,"end_time":(NOW+3600).saturating_sub(now),"activity":0,
                "junior_status":0,"senior_status":0,"reward_list":[]}),
            29620 => json!({"end_time":(NOW+3600).saturating_sub(now),"activity":0,
                "junior_status":0,"senior_status":0,"reward_list":[]}),
            16601 => {
                self.battlepass_read = false;
                json!({"holiday_list":[]})
            }
            _ => panic!("unexpected default daily command {command} {request}; trace={:?}", self.commands),
        };
        frame(command,response)
    }

    async fn serve(&mut self, peer: &mut TcpStream, started: Instant) {
        while let Some(request) = next(peer).await {
            self.commands.push(request.command);
            let frames = self.reply(request.command, decoded(&request), started);
            if !frames.is_empty() && peer.write_all(&frames).await.is_err() {
                break;
            }
        }
    }
}

#[tokio::test]
async fn manual_daily_local_default_chain_keeps_all_twenty_eight_steps_and_finalizer() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("settings.protected");
    let accounts_path = root.path().join("accounts.protected");
    let settings = Store::new(settings_path.clone());
    settings.create_local_workspace(None).unwrap();
    let source = settings.legacy_source().unwrap().unwrap();
    let accounts = AccountStore::new(accounts_path.clone());
    let mut account = NewAccount::temporary("recruit71".into(), "synthetic-password".into(), Channel::Gjx);
    account.binding = Some(Binding {rid:ROLE,server_id:SERVER.into(),name:"Fixture".into()});
    let saved = accounts.add(None, account).unwrap();
    let selection = accounts.select_batch(saved.revision.as_deref(), &[saved.accounts[0].id.clone()]).unwrap();
    let settings_before = fs::read(&settings_path).unwrap();
    let accounts_before = fs::read(&accounts_path).unwrap();
    let lock_before = fs::metadata(source.join("unattended.lock")).unwrap();
    let Fixture {root, authority, actor, peer, native_started,..} =
        Fixture::bind(root,source.clone(),accounts_path.clone(),settings,Purpose::Daily).await;
    let (service,admission,http) = authority.arena315_into_service().await;
    // Joint dispatch already reported hangji, so it needs no separate check.
    for step_group in ORDER[..ORDER.len()-1].chunks(8) {
        http.repeat_first_pending_for_fixture(step_group.len());
    }
    http.allow_one_license_refresh_for_fixture();
    service.recruit180_connected_selected_fixture(selection.into_iter().next().unwrap().1).await.unwrap();
    let free_path = admission.reward_admission().journal_path.clone();
    let mut actor = actor.unwrap();
    let mut peer = peer.unwrap();
    let mut world = World::new();
    let mut assets = frame(10302,world.arena.wallet.clone());
    assets.extend(frame(10350,json!({"holiday_assets":[]})));
    peer.write_all(&assets).await.unwrap();
    let input = actor.stonedun_reads.input_counter();
    for command in [10302,10350] {
        let packet = stonedun_native_read::read_observed_packet(
            &mut actor.stream,&mut actor.buffer,&actor.codec,&mut actor.sequence,&input,
        ).await.unwrap();
        assert_eq!(packet.command,command);
        actor.remember(packet).unwrap();
    }
    let work = async {
        let result = service.run_manual_daily(7,ROLE,SERVER.into(),admission,false).await;
        service.disconnect().await;
        result
    };
    let (batch, (), ()) = tokio::join!(Box::pin(work), Box::pin(actor.run()), Box::pin(world.serve(&mut peer,native_started)));
    let batch = batch.unwrap();
    let rows = batch.results.iter().map(|row|(row.task,&row.kind,&row.detail)).collect::<Vec<_>>();
    assert_eq!(rows.iter().map(|row|row.0).collect::<Vec<_>>(),ORDER,
        "stop={:?}; {rows:?}; wire={:?}",batch.stop_reason,world.commands);
    assert!(batch.remaining.is_empty() && batch.stop_reason.is_none(),"{:?}; {rows:?}",batch.stop_reason);
    assert!(batch.results.iter().all(|row|!matches!(row.kind,Kind::Failed|Kind::Pending|Kind::Deferred)),"{rows:?}");
    let (unread, requests) = http.completed();
    assert_eq!(unread,0);
    assert!((ORDER.len()+1..=ORDER.len()+2).contains(&requests.len()),"{requests:?}");
    let policy = "https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update-policy.json";
    let license = requests[1].as_str();
    assert_eq!(requests[0],policy);
    assert!(license.starts_with("https://docs.qq.com/dop-api/opendoc?"));
    assert_eq!(requests.iter().filter(|url|url.as_str()==policy).count(),ORDER.len());
    assert!(requests.windows(2).all(|pair|pair[1]==policy || (pair[0]==policy && pair[1]==license)),"{requests:?}");
    assert_eq!(world.writes,[14101,21009,23607,20203,20203,20203,20203,20203,10406,20301,20301,20301,20301]);
    assert!(world.commands.contains(&11027) && world.commands.contains(&13030));
    assert!(world.commands.contains(&23800) && world.commands.contains(&13017));
    assert_eq!(world.commands.iter().filter(|&&command|command==16601).count(),2);

    let history = crate::history::Store::new(&free_path.with_file_name("run-history-v1.sqlite3"));
    assert!(batch.history_error.is_none(),"{:?}",batch.history_error);
    let record = history.get(batch.history_id.as_deref().expect("daily history ID")).unwrap().unwrap();
    assert_eq!((record.role.rid,record.role.server_id.as_str()),(ROLE,SERVER));
    assert!(record.remaining.is_empty() && record.verification.is_empty());
    assert_eq!(record.results.iter().map(|row|row.task.as_str()).collect::<Vec<_>>(),ORDER);
    let history_groups = record.steps.chunk_by(|left,right|left.task==right.task).collect::<Vec<_>>();
    assert_eq!(history_groups.len(),ORDER.len());
    for (events,key) in history_groups.into_iter().zip(ORDER) {
        assert_eq!((events[0].task.as_str(),events[0].phase),(key,ManualDailyPhase::Started));
        assert!(matches!(events.last().unwrap().phase,ManualDailyPhase::Completed|ManualDailyPhase::Skipped),"{events:?}");
        if key!="dispatch" {
            assert_eq!(events.len(),2,"{events:?}");
        }
    }

    let free = Connection::open_with_flags(&free_path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let confirmed = free.prepare("SELECT task, state FROM free_reward_receipts ORDER BY rowid").unwrap()
        .query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?))).unwrap()
        .collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(confirmed,["sign","dailygift","goldtouch","mainquest","actbox","actbox","actbox","actbox"]
        .map(|task|(task.to_owned(),"confirmed".to_owned())));
    let economic = source.join("diamond_spending.sqlite3");
    let arena = states235(&economic);
    assert_eq!(arena.len(),5);
    assert!(arena.iter().all(|(_,row)|serde_json::from_str::<Value>(row).unwrap()["state"]=="complete"));
    let db = Connection::open_with_flags(economic,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
    assert_eq!(fs::read(settings_path).unwrap(),settings_before);
    assert_eq!(fs::read(accounts_path).unwrap(),accounts_before);
    let lock = source.join("unattended.lock");
    assert_eq!(fs::read(&lock).unwrap(),b"");
    assert_eq!(fs::metadata(lock).unwrap().created().unwrap(),lock_before.created().unwrap());
    for name in ["task_params.json","unattended_settings.json","unattended.json"] {
        assert!(!source.join(name).exists(),"{name}");
    }
    assert!(!root.path().join("caretaker.protected").exists());
}
