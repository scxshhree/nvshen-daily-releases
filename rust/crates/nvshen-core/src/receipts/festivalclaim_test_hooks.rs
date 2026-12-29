//! Test-only points reached by the actual Permit, SQL wait and socket path.
use crate::login::service::festivalclaim_scope::StageScope;
type Hook=(&'static str,Box<dyn FnOnce(&StageScope)>);
thread_local!{static HOOK:std::cell::RefCell<Option<Hook>>=const{std::cell::RefCell::new(None)};static PARTIAL:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
pub(crate) fn set(point:&'static str,hook:Box<dyn FnOnce(&StageScope)>){HOOK.with(|slot|{assert!(slot.borrow().is_none());*slot.borrow_mut()=Some((point,hook));});}
pub(crate) fn point(point:&'static str,scope:&StageScope){let hook=HOOK.with(|slot|{let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(held,_)|*held==point){slot.take()}else{None}});if let Some((_,hook))=hook{hook(scope);}}
pub(crate) fn partial_next(){PARTIAL.with(|slot|assert!(!slot.replace(true)));}
pub(crate) fn take_partial(command:u16,bytes:&[u8])->Option<usize>{if command==16604&&PARTIAL.with(|slot|slot.replace(false)){Some(bytes.len()-1)}else{None}}
pub(crate) fn reset(){HOOK.with(|slot|*slot.borrow_mut()=None);PARTIAL.with(|slot|slot.set(false));}

// Only the new native matrix installs these observers. They borrow the real
// objects at a synchronous boundary with no outstanding network read.
type CreditBoundary=Box<dyn FnMut(&StageScope,&crate::festivalclaim::Inventory,&crate::transport::Packet)>;
type CreditDelivery=Box<dyn FnMut(&StageScope,&crate::festivalclaim::Inventory,&crate::festivalclaim::Inventory,&crate::transport::Packet,&[crate::transport::Packet],&[crate::transport::festivalclaim_read::CompletedReadWindow])>;
thread_local! {
    static CREDIT_BOUNDARY:std::cell::RefCell<Option<CreditBoundary>>=const{std::cell::RefCell::new(None)};
    static CREDIT_DELIVERY:std::cell::RefCell<Option<CreditDelivery>>=const{std::cell::RefCell::new(None)};
    static CREDIT_NONCE:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
    static CREDIT_NONCE_REACHED:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
}
pub(crate) fn credit_install(boundary:CreditBoundary,delivery:CreditDelivery){
    CREDIT_BOUNDARY.with(|slot|{assert!(slot.borrow().is_none());*slot.borrow_mut()=Some(boundary);});
    CREDIT_DELIVERY.with(|slot|{assert!(slot.borrow().is_none());*slot.borrow_mut()=Some(delivery);});
}
pub(crate) fn credit_boundary(scope:&StageScope,before:&crate::festivalclaim::Inventory,ack:&crate::transport::Packet){
    CREDIT_BOUNDARY.with(|slot|{if let Some(hook)=slot.borrow_mut().as_mut(){hook(scope,before,ack);}});
}
pub(crate) fn credit_delivery(scope:&StageScope,before:&crate::festivalclaim::Inventory,after:&crate::festivalclaim::Inventory,ack:&crate::transport::Packet,history:&[crate::transport::Packet],windows:&[crate::transport::festivalclaim_read::CompletedReadWindow]){
    CREDIT_DELIVERY.with(|slot|{if let Some(hook)=slot.borrow_mut().as_mut(){hook(scope,before,after,ack,history,windows);}});
}
pub(crate) fn credit_change_nonce_on_actual_read(){CREDIT_NONCE.with(|slot|assert!(!slot.replace(true)));}
pub(crate) fn credit_actual_read_nonce(nonce:&mut crate::assets::SessionNonce){
    if CREDIT_NONCE.with(|slot|slot.replace(false)){
        let next=crate::assets::SessionNonce::generate();assert_ne!(next,*nonce);*nonce=next;
        CREDIT_NONCE_REACHED.with(|slot|slot.set(true));
    }
}
pub(crate) fn credit_nonce_reached()->bool{CREDIT_NONCE_REACHED.with(|slot|slot.get())}
pub(crate) fn credit_reset(){
    CREDIT_BOUNDARY.with(|slot|*slot.borrow_mut()=None);CREDIT_DELIVERY.with(|slot|*slot.borrow_mut()=None);
    CREDIT_NONCE.with(|slot|slot.set(false));CREDIT_NONCE_REACHED.with(|slot|slot.set(false));
}
