use super::*;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Identity {
    pid: u32,
    created: u64,
    image: PathBuf,
}
pub(super) struct ExitWitness {
    _private: (),
}
#[cfg(test)]
impl ExitWitness {
    pub(super) fn fixture() -> Self {
        Self { _private: () }
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::{ffi::c_void, os::windows::ffi::OsStringExt};
    type Handle = *mut c_void;
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn GetProcessTimes(
            handle: Handle,
            created: *mut FileTime,
            exited: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn QueryFullProcessImageNameW(
            handle: Handle,
            flags: u32,
            name: *mut u16,
            size: *mut u32,
        ) -> i32;
        fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
        fn CloseHandle(handle: Handle) -> i32;
    }
    pub(super) struct Process {
        handle: Handle,
        identity: Identity,
    }
    impl Drop for Process {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
    impl Process {
        pub(super) fn open(pid: u32) -> Result<Self> {
            if pid == 0 {
                return Err("更新等待进程无效".into());
            }
            let handle = unsafe { OpenProcess(0x100000 | 0x1000, 0, pid) };
            if handle.is_null() {
                return Err("无法确认原程序进程，未替换".into());
            }
            let mut result = Self {
                handle,
                identity: Identity {
                    pid,
                    created: 0,
                    image: PathBuf::new(),
                },
            };
            let (mut created, mut exited, mut kernel, mut user) = (
                FileTime::default(),
                FileTime::default(),
                FileTime::default(),
                FileTime::default(),
            );
            if unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) }
                == 0
            {
                return Err("无法确认原程序创建时间".into());
            }
            let mut path = [0_u16; 32768];
            let mut length = path.len() as u32;
            if unsafe { QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut length) } == 0
                || length == 0
            {
                return Err("无法确认原程序路径".into());
            }
            result.identity.created = (created.high as u64) << 32 | created.low as u64;
            result.identity.image = canonical_exe(&PathBuf::from(std::ffi::OsString::from_wide(
                &path[..length as usize],
            )))?;
            Ok(result)
        }
        pub(super) fn wait(self, expected: &Identity, timeout: Duration) -> Result<ExitWitness> {
            if &self.identity != expected {
                return Err("原程序 PID 已复用或路径变化，未替换".into());
            }
            let start = Instant::now();
            loop {
                match unsafe { WaitForSingleObject(self.handle, 200) } {
                    0 => return Ok(ExitWitness { _private: () }),
                    258 if start.elapsed() < timeout => {}
                    258 => return Err("原程序尚未退出，未替换".into()),
                    _ => return Err("等待原程序退出失败".into()),
                }
            }
        }
        pub(super) fn identity(&self) -> &Identity {
            &self.identity
        }
    }
// Insert inside process.rs's cfg(windows) native module.
pub(super) fn alive_exact(expected: &Identity) -> Result<bool> {
    if expected.pid == 0 || expected.created == 0 {
        return Err("暂存进程身份无效".into());
    }
    let handle = unsafe { OpenProcess(0x100000 | 0x1000, 0, expected.pid) };
    if handle.is_null() {
        return if std::io::Error::last_os_error().raw_os_error() == Some(87) {
            Ok(false)
        } else {
            Err("无法证明暂存进程已经退出，保留文件".into())
        };
    }
    // Keep a handle to the exact kernel process while checking creation time.
    let result = (|| {
        let (mut created, mut exited, mut kernel, mut user) = (
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
        );
        if unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) }
            == 0
        {
            return Err("无法读取暂存进程创建时间".into());
        }
        let creation = (created.high as u64) << 32 | created.low as u64;
        if creation != expected.created {
            return Ok(false);
        } // PID reused: original owner has exited.
        match unsafe { WaitForSingleObject(handle, 0) } {
            0 => Ok(false),
            258 => {
                let mut path = [0u16; 32768];
                let mut length = path.len() as u32;
                if unsafe { QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut length) }
                    == 0
                    || length == 0
                {
                    return Err("无法确认暂存进程映像".into());
                }
                let image = canonical_exe(&PathBuf::from(std::ffi::OsString::from_wide(
                    &path[..length as usize],
                )))?;
                if image != expected.image {
                    return Err("暂存进程映像与保留记录不一致".into());
                }
                Ok(true)
            }
            _ => Err("无法确认暂存进程退出状态".into()),
        }
    })();
    unsafe {
        CloseHandle(handle);
    }
    result
}

    pub(super) fn current(target: &Path) -> Result<Identity> {
        let process = Process::open(std::process::id())?;
        if process.identity.image != target {
            return Err("原程序路径与当前进程不匹配".into());
        }
        Ok(process.identity.clone())
    }
    #[cfg(test)]
    pub(super) fn inspect(pid: u32) -> Result<Identity> {
        Ok(Process::open(pid)?.identity.clone())
    }
}

impl Identity {
// Insert in process.rs's impl Identity.
pub(super) fn belongs_to(&self, target: &Path) -> bool {
    self.image == target && self.pid != 0 && self.created != 0
}
pub(super) fn alive_exact(&self) -> Result<bool> {
    #[cfg(windows)]
    {
        native::alive_exact(self)
    }
    #[cfg(not(windows))]
    {
        Err("更新进程所有权核查目前仅支持 Windows".into())
    }
}

    pub(super) fn current(target: &Path) -> Result<Self> {
        #[cfg(windows)]
        {
            native::current(target)
        }
        #[cfg(not(windows))]
        {
            let _ = target;
            Err("更新助手仅支持 Windows".into())
        }
    }
    pub(super) fn matches_current(&self, target: &Path) -> Result<()> {
        if Self::current(target)? != *self {
            return Err("更新请求不属于当前主程序进程".into());
        }
        Ok(())
    }
    #[cfg(test)]
    pub(super) fn fixture(target: &Path) -> Self {
        Self {
            pid: 1,
            created: 1,
            image: target.to_owned(),
        }
    }
    #[cfg(all(test, windows))]
    pub(super) fn inspect(pid: u32) -> Result<Self> {
        native::inspect(pid)
    }
}

pub(super) struct Parent {
    #[cfg(windows)]
    process: native::Process,
    identity: Identity,
}
impl Parent {
    pub(super) fn capture(identity: &Identity, target: &Path) -> Result<Self> {
        if identity.image != target || identity.created == 0 {
            return Err("更新原进程身份无效".into());
        }
        #[cfg(windows)]
        {
            let process = native::Process::open(identity.pid)?;
            if process.identity() != identity {
                return Err("原程序 PID 已复用或路径变化".into());
            }
            Ok(Self {
                process,
                identity: identity.clone(),
            })
        }
        #[cfg(not(windows))]
        {
            Err("更新助手仅支持 Windows".into())
        }
    }
    pub(super) fn wait(self, timeout: Duration) -> Result<ExitWitness> {
        #[cfg(windows)]
        {
            self.process.wait(&self.identity, timeout)
        }
        #[cfg(not(windows))]
        {
            let _ = (self, timeout);
            Err("更新助手仅支持 Windows".into())
        }
    }
}
