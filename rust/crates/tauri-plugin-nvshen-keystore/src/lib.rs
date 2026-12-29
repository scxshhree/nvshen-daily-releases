//! Android credential, document, installed-package and clipboard providers.
#[cfg(target_os="android")]
mod android;
pub mod documents;
#[cfg(target_os="android")]
pub use installed::{installed_package, write_clipboard_text, InstalledPackage};
#[cfg(target_os="android")]
pub use installed::{install_update_apk, installed_package_sync, ApkInstallStatus};
#[cfg(target_os="android")]
pub use activity::is_resumed as activity_resumed;
#[cfg(target_os="android")]
mod activity;
#[cfg(target_os="android")]
mod installed {
    use serde::{Deserialize, Serialize};
    use tauri::{plugin::PluginHandle, AppHandle, Manager, Runtime};

    pub(super) struct Reader<R: Runtime>(pub(super) PluginHandle<R>);

    #[derive(Clone, Deserialize, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct InstalledPackage {
        pub package_name: String,
        version_name: Option<String>,
        pub version_code: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub release_sequence: Option<String>,
        installer_package: Option<String>,
    }

    pub async fn installed_package<R: Runtime>(app: &AppHandle<R>) -> Option<InstalledPackage> {
        let reader = app.try_state::<Reader<R>>()?;
        reader.0.run_mobile_plugin_async("installedPackage", ()).await.ok()
    }

    pub fn installed_package_sync<R: Runtime>(app: &AppHandle<R>) -> Option<InstalledPackage> {
        let reader = app.try_state::<Reader<R>>()?;
        reader.0.run_mobile_plugin("installedPackage", ()).ok()
    }


    #[derive(Deserialize, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub enum ApkInstallStatus { SettingsOpened, InstallerOpened }

    pub async fn install_update_apk<R: Runtime>(
        app: &AppHandle<R>, path: &std::path::Path, version_code: u64, release_sequence: u64, sha256: &str,
    ) -> Result<ApkInstallStatus, String> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Input<'a> {
            path: &'a std::path::Path,
            version_code: String,
            release_sequence: String,
            sha256: &'a str,
        }
        #[derive(Deserialize)]
        struct Outcome { status: ApkInstallStatus }
        let reader = app.try_state::<Reader<R>>().ok_or("Android 系统安装器不可用")?;
        let value: Outcome = reader.0.run_mobile_plugin_async(
            "installUpdateApk", Input {
                path, version_code: version_code.to_string(),
                release_sequence: release_sequence.to_string(), sha256,
            },
        ).await.map_err(|error| error.to_string())?;
        Ok(value.status)
    }

    pub async fn write_clipboard_text<R: Runtime>(app: &AppHandle<R>, text: &str) -> Result<(), String> {
        #[derive(Serialize)]
        struct Text<'a> { text: &'a str }
        let reader = app.try_state::<Reader<R>>().ok_or("Android 剪贴板不可用")?;
        reader.0.run_mobile_plugin_async("writeClipboardText", Text { text }).await
            .map_err(|_| "Android 剪贴板写入未完成".into())
    }
}
pub fn init<R:tauri::Runtime>()->tauri::plugin::TauriPlugin<R>{
    tauri::plugin::Builder::new("nvshen-keystore").setup(|_app,api|{
        #[cfg(target_os="android")]
        {
            android::retain_native_entry();
            documents::retain_native_entry();
            activity::retain_native_entry();
            use tauri::Manager;
            let plugin = api.register_android_plugin("com.nvshen.keystore","KeystorePlugin")?;
            _app.manage(installed::Reader(plugin));
            if !nvshen_core::credentials::android::initialized(){return Err(std::io::Error::other("Android credential provider initialization failed").into());}
            if !documents::initialized(){return Err(std::io::Error::other("Android migration document provider initialization failed").into());}
        }
        #[cfg(not(target_os="android"))]
        let _=api;
        Ok(())
    }).build()
}
