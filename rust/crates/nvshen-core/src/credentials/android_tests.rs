//! Portable framing tests only. Real AES/GCM/Keystore tests live on Android.
use super::*;
use std::sync::atomic::{AtomicUsize,Ordering};
struct NoCrypto{calls:AtomicUsize}
impl Provider for NoCrypto{
    fn encrypt(&self,_:&[u8],_:&[u8])->Result<Zeroizing<Vec<u8>>,Error>{self.calls.fetch_add(1,Ordering::SeqCst);Err(Error::Protection)}
    fn decrypt(&self,_:&[u8],aad:&[u8])->Result<Zeroizing<Vec<u8>>,Error>{assert_eq!(aad,AAD);self.calls.fetch_add(1,Ordering::SeqCst);Err(Error::Protection)}
}
fn envelope(payload:&[u8])->String{format!("{PREFIX}{}",STANDARD.encode(payload))}
#[test]
fn wrong_platform_plaintext_bad_base64_version_and_lengths_never_reach_android_key_provider(){
    let provider=NoCrypto{calls:AtomicUsize::new(0)};
    for value in ["plain-password".to_owned(),"dpapi-user-v1:AA==".into(),format!("{PREFIX}!"),envelope(&[1;28]),envelope(&[2;29]),format!("{PREFIX}{}","A".repeat(MAX_SEALED.div_ceil(3)*4+4))]{assert_eq!(unprotect_with(&provider,&value),Err(Error::Invalid));}
    assert_eq!(provider.calls.load(Ordering::SeqCst),0);
    assert_eq!(protect_with(&provider,&vec![0;MAX_BYTES+1]),Err(Error::Invalid));assert_eq!(provider.calls.load(Ordering::SeqCst),0);
}
#[test]
fn authenticated_decryption_failure_is_propagated_without_returning_plaintext_or_rewriting_input(){
    let provider=NoCrypto{calls:AtomicUsize::new(0)};let value=envelope(&[1;29]);let before=value.clone();
    assert_eq!(unprotect_with(&provider,&value),Err(Error::Protection));assert_eq!(value,before);assert_eq!(provider.calls.load(Ordering::SeqCst),1);
    assert_eq!(protect_with(&provider,b"test-only"),Err(Error::Protection));
}
#[test]
fn envelope_boundary_accepts_exact_empty_and_maximum_ciphertext_shapes_only(){
    for length in [MIN_BYTES,MAX_SEALED]{let mut bytes=vec![0;length];bytes[0]=1;assert_eq!(decode(&envelope(&bytes)).unwrap().as_slice(),bytes);}
    let mut bytes=vec![0;MAX_SEALED+1];bytes[0]=1;assert_eq!(decode(&envelope(&bytes)),Err(Error::Invalid));
}
#[test]
fn provider_cannot_return_a_plaintext_shaped_or_truncated_result(){
    struct Broken;
    impl Provider for Broken{
        fn encrypt(&self,_:&[u8],_:&[u8])->Result<Zeroizing<Vec<u8>>,Error>{Ok(Zeroizing::new(vec![1;29]))}
        fn decrypt(&self,_:&[u8],_:&[u8])->Result<Zeroizing<Vec<u8>>,Error>{Ok(Zeroizing::new(vec![0;3]))}
    }
    assert_eq!(protect_with(&Broken,b"three"),Err(Error::Protection));assert_eq!(unprotect_with(&Broken,&envelope(&[1;29])),Err(Error::Protection));
}
