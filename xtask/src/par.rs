//! Running things side by side: a small worker pool, the test steps as
//! processes of their own, and the lock that keeps two test runs on one
//! PC apart.

use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How many jobs the pool runs at once by default: three quarters of the
/// host's threads, so that the PC stays usable.
pub fn workers() -> usize {
    (thread::available_parallelism().map_or(4, |n| n.get()) * 3 / 4).max(1)
}

/// Runs `f` on every item, up to `workers` at once; the results in the
/// items' order.
pub fn map<T: Sync, R: Send>(items: &[T], workers: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let out: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    thread::scope(|s| {
        for _ in 0..workers.min(items.len()) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(i) else { break };
                    *out[i].lock().unwrap() = Some(f(item));
                }
            });
        }
    });
    out.into_iter().map(|m| m.into_inner().unwrap().expect("every item was run")).collect()
}

/// The folder every worktree of this repository shares (the main
/// checkout's `build/shared`): the lock and the Windows results. A
/// checkout git knows nothing of uses its own `build/shared`.
pub fn shared_dir() -> Result<PathBuf, String> {
    let root = crate::root();
    let common = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(&root)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()));
    let base = common.as_deref().and_then(Path::parent).unwrap_or(&root);
    let dir = base.join("build").join("shared");
    fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    Ok(dir)
}

/// Set for the steps a run starts, which work under its lock.
const LOCK_HELD: &str = "OPOS_TEST_LOCK_HELD";

/// Something of the PC held for one worktree's tests. The system frees it
/// when the process ends, however it ends.
pub struct Lock(#[allow(dead_code)] Option<File>);

/// Holds the PC for a full test run: those of other worktrees wait, as two
/// at once would slow each other's timing down.
pub fn test_lock() -> Result<Lock, String> {
    if env::var_os(LOCK_HELD).is_some() {
        return Ok(Lock(None));
    }
    lock("test.lock", "another test run on this PC to finish")
}

/// Holds Windows's desktop, for programs that need its foreground window
/// or its console: full runs and runs of a few programs take turns.
pub fn desktop_lock() -> Result<Lock, String> {
    lock("desktop.lock", "another worktree's window programs to finish on Windows")
}

fn lock(name: &str, what: &str) -> Result<Lock, String> {
    let path = shared_dir()?.join(name);
    let file = File::create(&path).map_err(|e| format!("creating {}: {e}", path.display()))?;
    if file.try_lock().is_err() {
        println!("    waiting for {what}");
        let t0 = Instant::now();
        file.lock().map_err(|e| format!("locking {}: {e}", path.display()))?;
        println!("    waited {} s", t0.elapsed().as_secs());
    }
    Ok(Lock(Some(file)))
}

/// A step's log and report files.
fn step_files(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    (dir.join(format!("{name}.log")), dir.join(format!("{name}.report")))
}

/// Where a step started by [`steps`] leaves its report.
pub fn report_file(dir: &Path, name: &str) -> PathBuf {
    step_files(dir, name).1
}

/// Runs the steps `names` at once, each as `xtask step <name>`. Its output
/// is kept in memory (writing it to a file would hold the step up while the
/// disk is busy, and its guest's clock runs on), printed when the step ends
/// and left in `<name>.log`. Every step runs
/// to its end even when another fails; the error names all that failed.
/// Returns their reports joined in `names`' order.
pub fn steps(names: &[&str], dir: &Path) -> Result<String, String> {
    struct Running<'a> {
        name: &'a str,
        child: Child,
        output: JoinHandle<Vec<u8>>,
        start: Instant,
    }
    let exe = env::current_exe().map_err(|e| format!("finding xtask: {e}"))?;
    fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    crate::step(&format!("Side by side: {}", names.join(", ")));
    let mut running = Vec::new();
    for &name in names {
        let _ = fs::remove_file(report_file(dir, name));
        let (mut reader, out) = io::pipe().map_err(|e| format!("a pipe for the step {name}: {e}"))?;
        let err = out.try_clone().map_err(|e| format!("a pipe for the step {name}: {e}"))?;
        let child = Command::new(&exe)
            .args(["step", name])
            .env(LOCK_HELD, "1")
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err)
            .spawn()
            .map_err(|e| format!("starting the step {name}: {e}"))?;
        crate::job::ends_with_us(&child);
        let output = thread::spawn(move || {
            let mut all = Vec::new();
            let _ = reader.read_to_end(&mut all);
            all
        });
        running.push(Running { name, child, output, start: Instant::now() });
    }
    let mut failed = Vec::new();
    while !running.is_empty() {
        thread::sleep(Duration::from_millis(50));
        let mut i = 0;
        while i < running.len() {
            let Some(status) = running[i].child.try_wait().map_err(|e| format!("waiting for {}: {e}", running[i].name))? else {
                i += 1;
                continue;
            };
            let r = running.remove(i);
            let log = r.output.join().unwrap_or_default();
            let _ = fs::write(step_files(dir, r.name).0, &log);
            println!("{}", String::from_utf8_lossy(&log).trim_end());
            println!("--- {} {} after {:.1} s", r.name, if status.success() { "passed" } else { "FAILED" }, r.start.elapsed().as_secs_f64());
            if !status.success() {
                failed.push(r.name);
            }
        }
    }
    if !failed.is_empty() {
        return Err(format!("failed: {} (logs in {})", failed.join(", "), dir.display()));
    }
    names.iter().map(|n| fs::read_to_string(report_file(dir, n)).map_err(|e| format!("the step {n} left no report: {e}"))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_keeps_the_order_and_runs_everything() {
        let items: Vec<u32> = (0..500).collect();
        assert_eq!(map(&items, 8, |i| i * 3), items.iter().map(|i| i * 3).collect::<Vec<_>>());
        assert_eq!(map(&items, 1, |i| i + 1).len(), 500);
        assert!(map(&[] as &[u32], 8, |i| *i).is_empty());
    }

    #[test]
    fn map_runs_side_by_side() {
        // Every job waits for all the others: this only ends if they run at
        // the same time.
        let gate = std::sync::Barrier::new(4);
        map(&[(); 4].map(|_| 1u8), 4, |_| gate.wait().is_leader());
    }
}
