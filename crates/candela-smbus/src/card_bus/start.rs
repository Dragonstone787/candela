//! Starting the process: no window, its stdin and stdout pipes to the service, and on
//! Windows in a job that ends with the service.

use super::client::{Process, Started};
use std::path::Path;
use std::process::{Child, Command, Stdio};

impl Process for Child {
    fn id(&self) -> u32 {
        Child::id(self)
    }

    fn kill(&mut self) {
        // (An error means it ended already.)
        let _ = Child::kill(self);
    }

    fn gone(&mut self) -> bool {
        // Windows says so once every thread of it has ended, those in a call into a
        // driver included.
        !matches!(self.try_wait(), Ok(None))
    }
}

/// Starts `program args`.
pub fn start(program: &Path, args: &[&str]) -> Result<Started, String> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};
        // No console at all: one without a window would be a process more.
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    let mut child = command.spawn().map_err(|e| format!("it can't be started: {e}"))?;
    #[cfg(windows)]
    if let Err(e) = job::add(&child) {
        // Its stdin closes with the service all the same.
        tracing::debug!("card bus: the process isn't in the service's job: {e}");
    }
    let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        return Err("it has no pipes".into());
    };
    Ok(Started { process: Box::new(child), to: Box::new(to), from: Box::new(from) })
}

#[cfg(windows)]
mod job {
    use std::io::{Error, Result};
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };

    /// A job whose processes end when its last handle closes. The service has the only
    /// one, and never closes it: Windows does, however the service ends.
    static JOB: OnceLock<isize> = OnceLock::new();

    pub fn add(child: &Child) -> Result<()> {
        let job = match JOB.get() {
            Some(&job) => job,
            None => {
                let new = create()?;
                let job = *JOB.get_or_init(|| new);
                if job != new {
                    // SAFETY: made just now, used by nobody.
                    unsafe { CloseHandle(new as _) };
                }
                job
            }
        };
        // SAFETY: a job handle that stays open, and the handle `child` owns.
        if unsafe { AssignProcessToJobObject(job as _, child.as_raw_handle()) } == 0 {
            return Err(Error::last_os_error());
        }
        Ok(())
    }

    fn create() -> Result<isize> {
        // SAFETY: plain calls; the structure is as long as stated and outlives them. The
        // handle is closed when it can't be used.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(Error::last_os_error());
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                let e = Error::last_os_error();
                CloseHandle(job);
                return Err(e);
            }
            Ok(job as isize)
        }
    }
}
