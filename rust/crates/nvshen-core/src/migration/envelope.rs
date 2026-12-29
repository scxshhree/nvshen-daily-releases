use super::{invalid, MAX_PACKAGE_BYTES};
use ring::{aead, pbkdf2, rand::{SecureRandom,SystemRandom}};
use std::num::NonZeroU32;
use zeroize::Zeroizing;

const MAGIC:&[u8;8]=b"NVTRNS2\0";
const HEADER:usize=50;
const ROUNDS:u32=600_000;
const TAG:usize=16;
pub fn valid_password(password:&str)->bool {
    password.len()>=12 && password.len()<=1024 && !password.contains('\0')
}
fn key(password:&str,salt:&[u8])->Result<aead::LessSafeKey,String> {
    if !valid_password(password) {return Err("迁移密码需为 12 至 1024 字节".into());}
    let mut raw=Zeroizing::new([0u8;32]);
    pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256,NonZeroU32::new(ROUNDS).ok_or_else(invalid)?,salt,password.as_bytes(),&mut raw[..]);
    Ok(aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM,&raw[..]).map_err(|_|invalid())?))
}
pub fn seal(password:&str,plain:&[u8])->Result<Vec<u8>,String> {
    if plain.len()>MAX_PACKAGE_BYTES-HEADER-TAG {return Err(invalid());}
    let random=SystemRandom::new();let mut salt=[0u8;16];let mut nonce=[0u8;12];
    random.fill(&mut salt).and_then(|_|random.fill(&mut nonce)).map_err(|_|invalid())?;
    let mut header=Vec::with_capacity(HEADER);header.extend_from_slice(MAGIC);header.extend_from_slice(&[1,1]);
    header.extend_from_slice(&ROUNDS.to_le_bytes());header.extend_from_slice(&salt);header.extend_from_slice(&nonce);header.extend_from_slice(&(plain.len()as u64).to_le_bytes());
    let cipher=key(password,&salt)?;let mut protected=Zeroizing::new(plain.to_vec());
    cipher.seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce),aead::Aad::from(header.as_slice()),&mut *protected).map_err(|_|invalid())?;
    header.extend_from_slice(&protected);Ok(header)
}
pub fn open(password:&str,sealed:&[u8])->Result<Zeroizing<Vec<u8>>,String> {
    if sealed.len()<HEADER+TAG||sealed.len()>MAX_PACKAGE_BYTES||&sealed[..8]!=MAGIC||sealed[8..10]!=[1,1] {return Err(invalid());}
    if u32::from_le_bytes(sealed[10..14].try_into().map_err(|_|invalid())?)!=ROUNDS {return Err(invalid());}
    let size=usize::try_from(u64::from_le_bytes(sealed[42..50].try_into().map_err(|_|invalid())?)).map_err(|_|invalid())?;
    if size.checked_add(HEADER+TAG)!=Some(sealed.len()) {return Err(invalid());}
    let cipher=key(password,&sealed[14..30])?;let nonce:[u8;12]=sealed[30..42].try_into().map_err(|_|invalid())?;
    let mut plain=Zeroizing::new(sealed[HEADER..].to_vec());
    let len=cipher.open_in_place(aead::Nonce::assume_unique_for_key(nonce),aead::Aad::from(&sealed[..HEADER]),plain.as_mut_slice()).map_err(|_|invalid())?.len();
    if len!=size {return Err(invalid());}plain.truncate(len);Ok(plain)
}
