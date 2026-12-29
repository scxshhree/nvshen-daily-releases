use base64::{engine::general_purpose::STANDARD, Engine};
use thiserror::Error;
use zeroize::Zeroizing;

const PREFIX: &str = "dpapi-user-v1:";
const MAX_BYTES: usize = 4 * 1024 * 1024;
#[cfg(any(target_os="android",test))]
pub mod android;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("本地密码保护在此平台尚不可用，未改为明文保存")]
    Unsupported,
    #[error("本地受保护密码格式无效，原文件未修改")]
    Invalid,
    #[error("密码保护无法完成，请使用原 Windows 用户与原电脑，或重新导入账号")]
    Protection,
    #[error("Android 本机密钥不可用或受保护记录验证失败，原文件未修改")]
    AndroidProtection,
}

/// Store-format namespace check only. Authentication is still performed by
/// unprotect with the current platform provider before a document is accepted.
pub(crate) fn has_native_prefix(value: &str) -> bool {
    #[cfg(target_os = "android")]
    { value.starts_with(android::PREFIX) }
    #[cfg(not(target_os = "android"))]
    { value.starts_with(PREFIX) }
}

pub fn protect(raw: &[u8]) -> Result<String, Error> {
    if raw.len() > MAX_BYTES {
        return Err(Error::Invalid);
    }
    #[cfg(target_os="android")]
    {android::protect(raw)}
    #[cfg(not(target_os="android"))]
    {Ok(format!("{PREFIX}{}", STANDARD.encode(crypt(raw, false)?)))}
}

pub fn unprotect(value: &str) -> Result<Zeroizing<Vec<u8>>, Error> {
    #[cfg(target_os="android")]
    {android::unprotect(value)}
    #[cfg(not(target_os="android"))]
    {
    let encoded = value
        .strip_prefix(PREFIX)
        .filter(|s| s.len() <= (MAX_BYTES + 65536) * 4 / 3)
        .ok_or(Error::Invalid)?;
    let bytes = Zeroizing::new(STANDARD.decode(encoded).map_err(|_| Error::Invalid)?);
    crypt(&bytes, true)
    }
}

#[cfg(not(any(windows,target_os="android")))]
fn crypt(_raw: &[u8], _decrypt: bool) -> Result<Zeroizing<Vec<u8>>, Error> {
    Err(Error::Unsupported)
}

#[cfg(windows)]
fn crypt(raw: &[u8], decrypt: bool) -> Result<Zeroizing<Vec<u8>>, Error> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    let size = u32::try_from(raw.len()).map_err(|_| Error::Invalid)?;
    let mut input = Zeroizing::new(raw.to_vec());
    let source = CRYPT_INTEGER_BLOB {
        cbData: size,
        pbData: input.as_mut_ptr(),
    };
    let mut target = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let description: Vec<u16> = "Nvshen local credentials\0".encode_utf16().collect();
    // DPAPI owns the output allocation. The guard clears it before LocalFree on every path.
    struct ProtectedOutput(CRYPT_INTEGER_BLOB);
    impl Drop for ProtectedOutput {
        fn drop(&mut self) {
            if !self.0.pbData.is_null() {
                unsafe {
                    let slice =
                        std::slice::from_raw_parts_mut(self.0.pbData, self.0.cbData as usize);
                    zeroize::Zeroize::zeroize(slice);
                    LocalFree(self.0.pbData.cast());
                }
            }
        }
    }
    let success = unsafe {
        if decrypt {
            CryptUnprotectData(
                &source,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut target,
            )
        } else {
            CryptProtectData(
                &source,
                description.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut target,
            )
        }
    };
    let output = ProtectedOutput(target);
    if success == 0 || output.0.pbData.is_null() || output.0.cbData as usize > MAX_BYTES + 65536 {
        return Err(Error::Protection);
    }
    let bytes = unsafe { std::slice::from_raw_parts(output.0.pbData, output.0.cbData as usize) };
    Ok(Zeroizing::new(bytes.to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_envelope_namespace_follows_the_native_provider_only() {
        assert!(!has_native_prefix("plaintext"));
        #[cfg(target_os = "android")]
        {
            assert!(has_native_prefix("android-keystore-aesgcm-v1:opaque"));
            assert!(!has_native_prefix("dpapi-user-v1:opaque"));
        }
        #[cfg(not(target_os = "android"))]
        {
            assert!(has_native_prefix("dpapi-user-v1:opaque"));
            assert!(!has_native_prefix("android-keystore-aesgcm-v1:opaque"));
        }
        // Prefix classification never grants decryption authority.
        assert!(unprotect("dpapi-user-v1:opaque").is_err());
        assert!(unprotect("android-keystore-aesgcm-v1:opaque").is_err());
    }

    #[test]
    fn rejects_plaintext_and_malformed_protected_values() {
        for value in [
            "plain-password",
            "dpapi-user-v2:AA==",
            "dpapi-user-v1:!",
            "dpapi-user-v1:AA==",
            "android-keystore-aesgcm-v1:AA==",
        ] {
            assert!(unprotect(value).is_err());
        }
        assert_eq!(protect(&vec![0; MAX_BYTES + 1]), Err(Error::Invalid));
    }

    #[cfg(windows)]
    #[test]
    fn current_user_dpapi_round_trip_and_tampering() {
        for text in ["", "fixture-password", "密码\0\n"] {
            let protected = protect(text.as_bytes()).unwrap();
            assert!(protected.starts_with(PREFIX));
            assert_eq!(unprotect(&protected).unwrap().as_slice(), text.as_bytes());
            let mut bytes = STANDARD
                .decode(protected.strip_prefix(PREFIX).unwrap())
                .unwrap();
            let index = bytes.len() - 1;
            bytes[index] ^= 1;
            assert!(unprotect(&format!("{PREFIX}{}", STANDARD.encode(bytes))).is_err());
        }
    }
}
