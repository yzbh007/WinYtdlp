//! Windows Job Object wrapper ensuring every spawned subprocess and all its descendants
//! (e.g. PyInstaller inner `yt-dlp.exe`, `ffmpeg.exe`, `AtomicParsley.exe`) are terminated
//! atomically on pause, cancel, completion, or app exit/crash.

use tokio::process::Child;

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::path::Path;
    use tokio::process::Child;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    unsafe extern "system" {
        fn CreateJobObjectW(lp_job_attributes: *const c_void, lp_name: *const u16) -> isize;
        fn SetInformationJobObject(
            h_job: isize,
            job_object_information_class: u32,
            lp_job_object_information: *const c_void,
            cb_job_object_information_length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(h_job: isize, h_process: isize) -> i32;
        fn TerminateJobObject(h_job: isize, u_exit_code: u32) -> i32;
        fn CloseHandle(h_object: isize) -> i32;
        fn SetFileAttributesW(lp_file_name: *const u16, dw_file_attributes: u32) -> i32;
    }

    pub struct ProcessJobGuard {
        handle: isize,
        assigned: bool,
    }

    // Win32 kernel HANDLEs are process-wide and safe to transfer across threads.
    unsafe impl Send for ProcessJobGuard {}
    unsafe impl Sync for ProcessJobGuard {}

    impl ProcessJobGuard {
        pub fn attach(child: &Child) -> Option<Self> {
            let raw_proc = child.raw_handle()? as isize;
            if raw_proc == 0 {
                return None;
            }

            // SAFETY: Standard Win32 Job Object lifecycle with valid repr(C) struct layout.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job == 0 {
                    return None;
                }

                let mut info = JobObjectExtendedLimitInformation::default();
                info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

                let ok_info = SetInformationJobObject(
                    job,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    (&raw const info).cast::<c_void>(),
                    size_of::<JobObjectExtendedLimitInformation>() as u32,
                );
                if ok_info == 0 {
                    CloseHandle(job);
                    return None;
                }

                let ok_assign = AssignProcessToJobObject(job, raw_proc);
                if ok_assign == 0 {
                    CloseHandle(job);
                    return None;
                }

                Some(Self {
                    handle: job,
                    assigned: true,
                })
            }
        }

        pub fn is_assigned(&self) -> bool {
            self.assigned
        }

        pub fn terminate(&mut self) {
            if self.handle != 0 {
                // SAFETY: `self.handle` is a valid Job Object handle owned by this guard.
                unsafe {
                    let _ = TerminateJobObject(self.handle, 1);
                }
            }
        }
    }

    impl Drop for ProcessJobGuard {
        fn drop(&mut self) {
            if self.handle != 0 {
                // SAFETY: Terminate any remaining descendants and close the kernel handle.
                unsafe {
                    let _ = TerminateJobObject(self.handle, 1);
                    let _ = CloseHandle(self.handle);
                }
                self.handle = 0;
            }
        }
    }

    pub fn mark_dir_hidden(path: &Path) {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is a valid NUL-terminated UTF-16 path string.
        unsafe {
            let _ = SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_HIDDEN);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;
    use tokio::process::Child;

    pub struct ProcessJobGuard;

    impl ProcessJobGuard {
        pub fn attach(_child: &Child) -> Option<Self> {
            None
        }

        pub fn is_assigned(&self) -> bool {
            false
        }

        pub fn terminate(&mut self) {}
    }

    pub fn mark_dir_hidden(_path: &Path) {}
}

pub use imp::{ProcessJobGuard, mark_dir_hidden};

/// Attach a freshly spawned child process to a kill-on-close Job Object.
pub fn attach_job_guard(child: &Child) -> Option<ProcessJobGuard> {
    ProcessJobGuard::attach(child)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::process::Stdio;
    use tokio::process::Command;

    #[tokio::test]
    async fn job_object_attaches_and_terminates_child() {
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/C", "ping -n 30 127.0.0.1 >nul"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = cmd.spawn().expect("spawn cmd.exe");

        let mut guard = attach_job_guard(&child).expect("attach Windows Job Object");
        assert!(guard.is_assigned());
        guard.terminate();

        let status = tokio::time::timeout(std::time::Duration::from_secs(3), child.wait())
            .await
            .expect("child should exit immediately after TerminateJobObject")
            .expect("wait on child");
        assert!(!status.success());
    }
}
