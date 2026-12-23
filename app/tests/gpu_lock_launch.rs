//! Regression test for I11: an ordinary product launch must not wait on the test GPU lock.
//!
//! The holder runs in a child process so the test process itself is not the lock owner. While the
//! shared lock file is held, `z3l --help` must finish promptly: it parses the command line and
//! prints usage without ever touching the GPU lock.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

const HOLD_CHILD_ENV: &str = "Z3L_GPU_LOCK_HOLD_CHILD";
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(5);

fn gpu_lock_path() -> PathBuf {
    std::env::temp_dir().join("z3l-gpu-test.lock")
}

/// Holds the shared lock until its standard input closes, or exits at once when someone else
/// already holds it (the test only needs the lock held while the product command runs).
#[test]
fn hold_gpu_lock_child() {
    if std::env::var_os(HOLD_CHILD_ENV).is_none() {
        return;
    }
    let path = gpu_lock_path();
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .expect("the GPU lock file opens");
    match file.try_lock() {
        Ok(()) => {
            println!("gpu-lock-holder: locked");
            let _ = std::io::stdout().flush();
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            file.unlock().expect("the holder releases the lock");
        }
        Err(std::fs::TryLockError::WouldBlock) => {
            println!("gpu-lock-holder: busy");
            let _ = std::io::stdout().flush();
        }
        Err(std::fs::TryLockError::Error(error)) => panic!("cannot lock the GPU lock: {error}"),
    }
}

/// The holder child and its stdout reader, kept alive until the child is waited on so its own
/// test-harness output never hits a closed pipe.
struct Holder {
    child: Child,
    stdout: BufReader<ChildStdout>,
    holding: bool,
}

/// Returns the holder child and whether it owns the lock; when another process already holds it
/// the child exits and is waited here before being returned. The caller waits on the live holder.
#[allow(clippy::zombie_processes)]
fn spawn_holder() -> Holder {
    let mut child = Command::new(std::env::current_exe().expect("the test binary path"))
        .args(["--exact", "hold_gpu_lock_child", "--nocapture"])
        .env(HOLD_CHILD_ENV, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("the holder child starts");
    let stdout = child.stdout.take().expect("the holder stdout pipe");
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line).expect("the holder writes its line");
        assert!(read > 0, "the holder exited before stating the lock state");
        if line.contains("gpu-lock-holder: locked") {
            return Holder { child, stdout: reader, holding: true };
        }
        if line.contains("gpu-lock-holder: busy") {
            let status = child.wait().expect("the busy holder exits");
            assert!(status.success(), "the busy holder exits cleanly: {status:?}");
            // Another process already holds the lock; no holder of our own is needed.
            return Holder { child, stdout: reader, holding: false };
        }
    }
}

#[test]
fn an_ordinary_product_command_does_not_wait_on_the_test_gpu_lock() {
    let mut held = spawn_holder();
    let mut command = Command::new(env!("CARGO_BIN_EXE_z3l"));
    command.arg("--help").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut product = command.spawn().expect("the product binary starts");
    let started = Instant::now();
    let status = loop {
        match product.try_wait().expect("the product child can be polled") {
            Some(status) => break status,
            None if started.elapsed() >= LAUNCH_TIMEOUT => {
                let _ = product.kill();
                let _ = product.wait();
                panic!(
                    "z3l --help waited on the held GPU lock {} for more than {LAUNCH_TIMEOUT:?}",
                    gpu_lock_path().display()
                );
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    assert!(status.success(), "z3l --help exits cleanly: {status:?}");
    let output = product.wait_with_output().expect("the product output reads");
    assert!(String::from_utf8_lossy(&output.stdout).contains("usage: z3l"), "z3l --help prints the usage text");

    if held.holding {
        let mut stdin = held.child.stdin.take().expect("the holder stdin pipe");
        stdin.write_all(b"done\n").expect("the holder is released");
        let status = held.child.wait().expect("the holder exits");
        assert!(status.success(), "the holder exits cleanly: {status:?}");
        let _ = &held.stdout;
    }
}
