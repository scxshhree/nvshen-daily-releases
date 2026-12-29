thread_local! {static PYRAMID:std::cell::Cell<bool>=const {std::cell::Cell::new(false)};}
pub(crate) struct PyramidEntry(std::marker::PhantomData<std::rc::Rc<()>>);
impl PyramidEntry{pub(crate) fn enter()->Self{PYRAMID.with(|s|assert!(!s.replace(true)));Self(std::marker::PhantomData)}}
impl Drop for PyramidEntry{fn drop(&mut self){PYRAMID.with(|s|assert!(s.replace(false)));}}
// Test-only catalog gate for qualifying still-disabled real task entrypoints.
use std::cell::Cell;
thread_local! {static ENDLESS2:Cell<bool>=const {Cell::new(false)};static BOSSREALM:Cell<bool>=const {Cell::new(false)};static HEAVEN:Cell<bool>=const {Cell::new(false)};static ELEMENT:Cell<bool>=const {Cell::new(false)};static ADMITTED:Cell<bool>=const {Cell::new(false)};static GUILD:Cell<bool>=const {Cell::new(false)};static GIFT:Cell<bool>=const {Cell::new(false)};static SWEEP:Cell<bool>=const {Cell::new(false)};}
pub(crate) struct SweepEntry(std::marker::PhantomData<std::rc::Rc<()>>);
impl SweepEntry {pub(crate) fn enter()->Self {SWEEP.with(|s|assert!(!s.replace(true)));Self(std::marker::PhantomData)}}
impl Drop for SweepEntry {fn drop(&mut self){SWEEP.with(|s|assert!(s.replace(false)));}}
pub(crate) struct GiftEntry(std::marker::PhantomData<std::rc::Rc<()>>);
impl GiftEntry {pub(crate) fn enter()->Self {GIFT.with(|s|assert!(!s.replace(true)));Self(std::marker::PhantomData)}}
impl Drop for GiftEntry {fn drop(&mut self){GIFT.with(|s|assert!(s.replace(false)));}}
pub(crate) struct GuildEntry(std::marker::PhantomData<std::rc::Rc<()>>);
impl GuildEntry {pub(crate) fn enter()->Self {GUILD.with(|s|assert!(!s.replace(true)));Self(std::marker::PhantomData)}}
impl Drop for GuildEntry {fn drop(&mut self){GUILD.with(|s|assert!(s.replace(false)));}}
pub(crate) struct PrivateEntry(std::marker::PhantomData<std::rc::Rc<()>>);
impl PrivateEntry {
    pub(crate) fn enter()->Self {
        ADMITTED.with(|slot|assert!(!slot.replace(true),"nested private recruit catalog admission"));Self(std::marker::PhantomData)
    }
}
impl Drop for PrivateEntry {
    fn drop(&mut self) {ADMITTED.with(|slot|assert!(slot.replace(false)));}
}
pub(crate) fn admitted(keys:&[String])->bool {
    let mut unique=std::collections::BTreeSet::new();if keys.is_empty()||keys.iter().any(|key|!unique.insert(key)){return false;}
    if GUILDSECRET.with(Cell::get)&&keys.iter().any(|key|key=="guildsecret")&&!keys.is_empty()&&keys.iter().all(|key|key=="guildsecret"||super::ENABLED.contains(&key.as_str())){return true;}
    if INTERSTELLAR.with(Cell::get)&&keys.iter().any(|key|key=="interstellar")&&!keys.is_empty()&&keys.iter().all(|key|key=="interstellar"||super::ENABLED.contains(&key.as_str())){return true;}
    // This exact closed mixed fixture already owns both original test entries.
    // Neither individual flag admits the other disabled task on its own.
    if BOSSREALM.with(Cell::get)&&ENDLESS2.with(Cell::get)&&keys.len()==2
        &&keys.iter().any(|key|key=="bossrealm")&&keys.iter().any(|key|key=="endless2") {return true;}
    if FESTIVALCLAIM.with(Cell::get)&&keys.iter().any(|key|key=="festivalclaim")&&!keys.is_empty()&&keys.iter().all(|key|key=="festivalclaim"||super::ENABLED.contains(&key.as_str())){return true;}
    if HEAVEN.with(Cell::get)&&keys.iter().any(|key|key=="heaven")&&!keys.is_empty()&&keys.iter().all(|key|key=="heaven"||super::ENABLED.contains(&key.as_str())) {return true;}
    if ENDLESS2.with(Cell::get)&&keys.iter().any(|key|key=="endless2")&&!keys.is_empty()&&keys.iter().all(|key|key=="endless2"||super::ENABLED.contains(&key.as_str())) {return true;}
    if PREPARATION.with(|slot|slot.borrow().as_deref()==Some(keys)) {return true;}
    let guild=GUILD.with(Cell::get)&&keys.iter().any(|key|key=="guildboss")&&!keys.is_empty()
        &&keys.iter().all(|key|key=="guildboss"||super::ENABLED.contains(&key.as_str()));
    let gift=GIFT.with(Cell::get)&&keys.iter().any(|key|key=="usegift")&&!keys.is_empty()
        &&keys.iter().all(|key|key=="usegift"||super::ENABLED.contains(&key.as_str()));
    let sweep=SWEEP.with(Cell::get)&&keys.iter().any(|key|key=="sweep")&&!keys.is_empty()
        &&keys.iter().all(|key|key=="sweep"||super::ENABLED.contains(&key.as_str()));
    (BOSSREALM.with(Cell::get)&&!keys.is_empty()&&keys.iter().any(|key|key=="bossrealm")&&keys.iter().all(|key|key=="bossrealm"||super::ENABLED.contains(&key.as_str())))||    (PYRAMID.with(std::cell::Cell::get)&&keys.iter().any(|key|key=="actclaim")&&keys.iter().all(|key|key=="actclaim"||super::ENABLED.contains(&key.as_str())))||(ELEMENT.with(Cell::get)&&keys.iter().any(|key|key=="element")&&!keys.is_empty()&&keys.iter().all(|key|key=="element"||super::ENABLED.contains(&key.as_str())))||sweep||gift||guild||ADMITTED.with(Cell::get) && keys.iter().any(|key|key=="recruit") && !keys.is_empty()
        && keys.iter().all(|key|key=="recruit" || super::ENABLED.contains(&key.as_str()))
}
thread_local!{static FESTIVALCLAIM:Cell<bool>=const{Cell::new(false)};}
pub(crate) struct FestivalclaimEntry(std::marker::PhantomData<std::rc::Rc<()>>);
impl FestivalclaimEntry{pub(crate) fn enter()->Self{FESTIVALCLAIM.with(|slot|assert!(!slot.replace(true)));Self(std::marker::PhantomData)}}
impl Drop for FestivalclaimEntry{fn drop(&mut self){FESTIVALCLAIM.with(|slot|assert!(slot.replace(false)));}}

// Transfer only an already-qualified test catalog selection to the one
// synchronous blocking preparation call. This module is cfg(test, windows).
thread_local! {static PREPARATION:std::cell::RefCell<Option<Vec<String>>>=const {std::cell::RefCell::new(None)};}
pub(crate) struct PreparationSelection(Option<Vec<String>>);
pub(crate) struct PreparationScope(Option<Vec<String>>,std::marker::PhantomData<std::rc::Rc<()>>);
impl PreparationSelection {
    pub(crate) fn capture(keys:&[String])->Self {
        let qualified=admitted(keys)||crate::plan(keys).is_ok_and(|plan|plan.runnable);
        Self(qualified.then(||keys.to_vec()))
    }
    pub(crate) fn enter(self)->PreparationScope {
        PreparationScope(PREPARATION.with(|slot|slot.replace(self.0)),std::marker::PhantomData)
    }
}
impl Drop for PreparationScope {fn drop(&mut self){PREPARATION.with(|slot|*slot.borrow_mut()=self.0.take());}}


pub(crate) struct ElementEntry(std::marker::PhantomData<std::rc::Rc<()>>);impl ElementEntry{pub(crate) fn enter()->Self{ELEMENT.with(|s|assert!(!s.replace(true)));Self(std::marker::PhantomData)}}impl Drop for ElementEntry{fn drop(&mut self){ELEMENT.with(|s|assert!(s.replace(false)));}}

pub(crate) struct HeavenEntry(std::marker::PhantomData<std::rc::Rc<()>>);impl HeavenEntry{pub(crate) fn enter()->Self{HEAVEN.with(|s|assert!(!s.replace(true)));Self(std::marker::PhantomData)}}impl Drop for HeavenEntry{fn drop(&mut self){HEAVEN.with(|s|assert!(s.replace(false)));}}

pub(crate) struct BossrealmEntry(std::marker::PhantomData<std::rc::Rc<()>>);impl BossrealmEntry{pub(crate) fn enter()->Self{BOSSREALM.with(|cell|assert!(!cell.replace(true)));Self(std::marker::PhantomData)}}impl Drop for BossrealmEntry{fn drop(&mut self){BOSSREALM.with(|cell|assert!(cell.replace(false)));}}

pub(crate) struct EndlessEntry(std::marker::PhantomData<std::rc::Rc<()>>);impl EndlessEntry{pub(crate) fn enter()->Self{ENDLESS2.with(|s|assert!(!s.replace(true)));Self(std::marker::PhantomData)}}impl Drop for EndlessEntry{fn drop(&mut self){ENDLESS2.with(|s|assert!(s.replace(false)));}}

#[test]
fn endless_ct_mixed_public_bossrealm_requires_original_closed_endless_owner(){
    let pair=vec!["bossrealm".into(),"endless2".into()];
    assert!(!admitted(&pair));
    {let _boss=BossrealmEntry::enter();assert!(admitted(&pair));}
    {let _endless=EndlessEntry::enter();assert!(admitted(&pair));}
    {let _boss=BossrealmEntry::enter();let _endless=EndlessEntry::enter();
        assert!(admitted(&pair));
        assert!(admitted(&["endless2".into(),"bossrealm".into()]));
        assert!(!admitted(&["bossrealm".into(),"endless2".into(),"endless2".into()]));
        assert!(!admitted(&["bossrealm".into(),"endless2".into(),"unsupported-task".into()]));
        let exact=PreparationSelection::capture(&pair).enter();assert!(admitted(&pair));drop(exact);
    }
    assert!(!admitted(&pair));
    assert!(super::ENABLED.contains(&"bossrealm"));assert!(super::ENABLED.contains(&"endless2"));
}

thread_local!{static GUILDSECRET:Cell<bool>=const{Cell::new(false)};}
pub(crate) struct GuildsecretEntry(std::marker::PhantomData<std::rc::Rc<()>>);
impl GuildsecretEntry{pub(crate) fn enter()->Self{GUILDSECRET.with(|slot|assert!(!slot.replace(true)));Self(std::marker::PhantomData)}}
impl Drop for GuildsecretEntry{fn drop(&mut self){GUILDSECRET.with(|slot|assert!(slot.replace(false)));}}
thread_local!{static INTERSTELLAR:Cell<bool>=const{Cell::new(false)};}
pub(crate) struct InterstellarEntry(std::marker::PhantomData<std::rc::Rc<()>>);
impl InterstellarEntry{pub(crate) fn enter()->Self{INTERSTELLAR.with(|slot|assert!(!slot.replace(true)));Self(std::marker::PhantomData)}}
impl Drop for InterstellarEntry{fn drop(&mut self){INTERSTELLAR.with(|slot|assert!(slot.replace(false)));}}
