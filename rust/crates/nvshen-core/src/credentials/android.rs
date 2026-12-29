//! Android envelope validation is portable. Only the Android host installs its
//! Keystore provider; no document or frontend input can select/replace a key.
use super::{Error,MAX_BYTES};
use base64::{engine::general_purpose::STANDARD,Engine};
use zeroize::Zeroizing;

pub const PREFIX:&str="android-keystore-aesgcm-v1:";
pub const AAD:&[u8]=b"nvshen.credentials/android-keystore-aesgcm-v1";
pub const NONCE_BYTES:usize=12;
pub const TAG_BYTES:usize=16;
const HEADER_BYTES:usize=1+NONCE_BYTES;
const MIN_BYTES:usize=HEADER_BYTES+TAG_BYTES;
const MAX_SEALED:usize=MAX_BYTES+MIN_BYTES;

/// Implemented only by the Android host's direct JNI bridge. Packed output is
/// version(1), nonce(12), ciphertext and GCM tag(16); AAD binds this namespace.
pub trait Provider:Send+Sync+'static{
    fn encrypt(&self,raw:&[u8],aad:&[u8])->Result<Zeroizing<Vec<u8>>,Error>;
    fn decrypt(&self,sealed:&[u8],aad:&[u8])->Result<Zeroizing<Vec<u8>>,Error>;
}

fn validate(sealed:&[u8])->Result<(),Error>{
    if !(MIN_BYTES..=MAX_SEALED).contains(&sealed.len())||sealed[0]!=1{return Err(Error::Invalid);}Ok(())
}
fn decode(value:&str)->Result<Zeroizing<Vec<u8>>,Error>{
    let encoded=value.strip_prefix(PREFIX).filter(|s|s.len()<=MAX_SEALED.div_ceil(3)*4).ok_or(Error::Invalid)?;
    let bytes=Zeroizing::new(STANDARD.decode(encoded).map_err(|_|Error::Invalid)?);
    validate(&bytes)?;
    if STANDARD.encode(bytes.as_slice())!=encoded{return Err(Error::Invalid);}Ok(bytes)
}
fn protect_with(provider:&dyn Provider,raw:&[u8])->Result<String,Error>{
    if raw.len()>MAX_BYTES{return Err(Error::Invalid);}
    let sealed=provider.encrypt(raw,AAD)?;validate(&sealed)?;
    if sealed.len()!=raw.len()+MIN_BYTES{return Err(Error::Protection);}
    Ok(format!("{PREFIX}{}",STANDARD.encode(sealed.as_slice())))
}
fn unprotect_with(provider:&dyn Provider,value:&str)->Result<Zeroizing<Vec<u8>>,Error>{
    let sealed=decode(value)?;let raw=provider.decrypt(&sealed,AAD)?;
    if raw.len()>MAX_BYTES||raw.len()+MIN_BYTES!=sealed.len(){return Err(Error::Protection);}Ok(raw)
}

#[cfg(target_os="android")]
static PROVIDER:std::sync::OnceLock<std::sync::Arc<dyn Provider>>=std::sync::OnceLock::new();
/// Called by the application-owned JNI initializer before credential stores.
/// A later Activity/plugin construction keeps the original context-free owner.
#[cfg(target_os="android")]
pub fn install_provider(provider:std::sync::Arc<dyn Provider>)->Result<(),Error>{
    PROVIDER.set(provider).map_err(|_|Error::Protection)
}
#[cfg(target_os="android")]
pub fn initialized()->bool{PROVIDER.get().is_some()}
#[cfg(target_os="android")]
pub(super) fn protect(raw:&[u8])->Result<String,Error>{protect_with(PROVIDER.get().ok_or(Error::Unsupported)?.as_ref(),raw)}
#[cfg(target_os="android")]
pub(super) fn unprotect(value:&str)->Result<Zeroizing<Vec<u8>>,Error>{
    // Wrong platform/format fails before attempting to create or use any key.
    let _=decode(value)?;unprotect_with(PROVIDER.get().ok_or(Error::Unsupported)?.as_ref(),value)
}

#[cfg(test)]
#[path="android_tests.rs"]
mod tests;
