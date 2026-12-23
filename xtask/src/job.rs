//! Children that must not outlive xtask: QEMU, the test steps and the
//! programs run on Windows. `Drop` ends them when a run ends or fails, but
//! one that is killed itself (by a time limit, by the task manager) drops
//! nothing. Its machines would go on beside the next run, as the system has
//! freed the lock that keeps two runs apart.

use std::process::Child;

/// Has `child`, and whatever it starts from now on, end when this process
/// ends, however that ends.
#[cfg(windows)]
pub fn ends_with_us(child: &Child) {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::ptr;
    use std::sync::OnceLock;

    /// JOBOBJECT_BASIC_LIMIT_INFORMATION.
    #[repr(C)]
    #[derive(Default)]
    struct Basic {
        process_time: i64,
        job_time: i64,
        flags: u32,
        working_set: [usize; 2],
        processes: u32,
        affinity: usize,
        priority: u32,
        scheduling: u32,
    }
    /// JOBOBJECT_EXTENDED_LIMIT_INFORMATION.
    #[repr(C)]
    #[derive(Default)]
    struct Extended {
        basic: Basic,
        io: [u64; 6],
        memory: [usize; 4],
    }
    const EXTENDED_LIMITS: i32 = 9;
    const KILL_ON_JOB_CLOSE: u32 = 0x2000;
    unsafe extern "system" {
        fn CreateJobObjectW(security: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(job: *mut c_void, class: i32, info: *const c_void, len: u32) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    }

    /// This process's job, by its handle. Nobody else has one and it is never
    /// closed here: the system does that, and with the last handle to it
    /// the job's processes end.
    static JOB: OnceLock<Option<usize>> = OnceLock::new();
    let job = *JOB.get_or_init(|| {
        let limits = Extended { basic: Basic { flags: KILL_ON_JOB_CLOSE, ..Basic::default() }, ..Extended::default() };
        // SAFETY: a new job without a name, and limits of the size given.
        unsafe {
            let job = CreateJobObjectW(ptr::null(), ptr::null());
            let set = !job.is_null() && SetInformationJobObject(job, EXTENDED_LIMITS, (&raw const limits).cast(), size_of::<Extended>() as u32) != 0;
            set.then_some(job as usize)
        }
    });
    // SAFETY: the job's handle and the child's, both open.
    let tied = job.is_some_and(|job| unsafe { AssignProcessToJobObject(job as *mut c_void, child.as_raw_handle()) } != 0);
    if !tied {
        println!("    process {} would outlive a killed run: {}", child.id(), std::io::Error::last_os_error());
    }
}

#[cfg(not(windows))]
pub fn ends_with_us(_: &Child) {}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::env;
    use std::io::{BufRead, BufReader, Read};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    /// The test starts itself as the run that is killed. That one's child
    /// has the same standard output, so the pipe ends only with both.
    #[test]
    fn a_killed_run_takes_its_children_along() {
        const RUN: &str = "OPOS_JOB_TEST_RUN";
        if env::var_os(RUN).is_some() {
            let mut child = Command::new("cmd").args(["/c", "ping -n 40 127.0.0.1 >nul"]).stdin(Stdio::null()).spawn().unwrap();
            ends_with_us(&child);
            println!("started");
            child.wait().unwrap();
            return;
        }
        let mut run = Command::new(env::current_exe().unwrap())
            .args(["--exact", "--nocapture", "job::tests::a_killed_run_takes_its_children_along"])
            .env(RUN, "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(run.stdout.take().unwrap());
        let mut line = String::new();
        while !line.contains("started") {
            line.clear();
            assert!(out.read_line(&mut line).unwrap() > 0, "the run did not start its child");
        }
        run.kill().unwrap();
        run.wait().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || tx.send(out.read_to_end(&mut Vec::new()).is_ok()));
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)), Ok(true), "the child goes on without the run");
    }
}
