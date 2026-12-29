use jni::{JNIEnv,JavaVM,objects::{GlobalRef,JByteArray,JObject,JValue},sys::{jboolean,JNI_FALSE,JNI_TRUE}};
use nvshen_core::credentials::{android::{self,Provider},Error};
use std::sync::Arc;
use zeroize::Zeroizing;
const MAX_INPUT:usize=4*1024*1024+29;
struct Keystore{vm:JavaVM,helper:GlobalRef}
pub(super) fn retain_native_entry(){
    // Keep the JNI export linked from this dependency under release LTO.
    std::hint::black_box(Java_com_nvshen_keystore_KeystorePlugin_installNative as *const ());
}

fn clear_array(env:&mut JNIEnv<'_>,array:&JByteArray<'_>){
    // Never describe a Java exception: its provider-specific text may contain
    // key aliases or caller data. Return the fixed credential error instead.
    let _=env.exception_clear();
    if let Ok(length)=env.get_array_length(array){
        if (0..=MAX_INPUT as i32).contains(&length){let zeros=vec![0i8;length as usize];let _=env.set_byte_array_region(array,0,&zeros);}
    }
    let _=env.exception_clear();
}
impl Keystore{
    fn call(&self,method:&str,input:&[u8],aad:&[u8])->Result<Zeroizing<Vec<u8>>,Error>{
        if input.len()>MAX_INPUT||aad!=android::AAD{return Err(Error::Invalid);}
        let mut env=self.vm.attach_current_thread().map_err(|_|Error::AndroidProtection)?;
        let work=env.with_local_frame(8,|env|->jni::errors::Result<Zeroizing<Vec<u8>>>{
            let argument=env.byte_array_from_slice(input)?;
            let context=match env.byte_array_from_slice(aad){Ok(context)=>context,Err(error)=>{clear_array(env,&argument);return Err(error);}};
            let result=env.call_method(self.helper.as_obj(),method,"([B[B)[B",&[JValue::Object(argument.as_ref()),JValue::Object(context.as_ref())]);
            clear_array(env,&argument);clear_array(env,&context);
            let output=JByteArray::from(result?.l()?);
            if output.is_null(){return Err(jni::errors::Error::NullPtr("Keystore output"));}
            let length=env.get_array_length(&output)?;
            if !(0..=MAX_INPUT as i32).contains(&length){clear_array(env,&output);return Err(jni::errors::Error::NullPtr("Keystore output size"));}
            let bytes=env.convert_byte_array(&output).map(Zeroizing::new);clear_array(env,&output);bytes
        });
        if work.is_err(){let _=env.exception_clear();}
        work.map_err(|_|Error::AndroidProtection)
    }
}
impl Provider for Keystore{
    fn encrypt(&self,raw:&[u8],aad:&[u8])->Result<Zeroizing<Vec<u8>>,Error>{self.call("encrypt",raw,aad)}
    fn decrypt(&self,sealed:&[u8],aad:&[u8])->Result<Zeroizing<Vec<u8>>,Error>{self.call("decrypt",sealed,aad)}
}

/// Called by the registered plugin constructor, before application setup reads
/// protected stores. The helper retains no Activity/WebView or exportable key.
#[no_mangle]
pub extern "system" fn Java_com_nvshen_keystore_KeystorePlugin_installNative(mut env:JNIEnv<'_>,_this:JObject<'_>,helper:JObject<'_>)->jboolean{
    let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
        if android::initialized(){return Ok::<(),Error>(());}
        if helper.is_null(){return Err(Error::AndroidProtection);}
        // Resolve the exact private native-facing methods before retaining it.
        let class=env.get_object_class(&helper).map_err(|_|Error::AndroidProtection)?;
        env.get_method_id(&class,"encrypt","([B[B)[B").map_err(|_|Error::AndroidProtection)?;
        env.get_method_id(&class,"decrypt","([B[B)[B").map_err(|_|Error::AndroidProtection)?;
        let provider=Keystore{vm:env.get_java_vm().map_err(|_|Error::AndroidProtection)?,helper:env.new_global_ref(helper).map_err(|_|Error::AndroidProtection)?};
        match android::install_provider(Arc::new(provider)){Ok(())=>Ok(()),Err(_)if android::initialized()=>Ok(()),Err(error)=>Err(error)}
    }));
    if matches!(result,Ok(Ok(()))){JNI_TRUE}else{let _=env.exception_clear();JNI_FALSE}
}
