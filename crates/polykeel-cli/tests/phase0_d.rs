#![cfg(windows)]

use std::{
    io::{self, Read},
    os::windows::io::AsRawHandle,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::ERROR_OPERATION_ABORTED, System::IO::CancelSynchronousIo};

const IDLE: Duration = Duration::from_millis(200);

fn supervise_stdin() {
    let (tx, rx) = mpsc::channel();
    let reader = thread::spawn(move || {
        let result = io::stdin().read(&mut [0]);
        tx.send(result).unwrap();
    });
    let reason = match rx.recv_timeout(IDLE) {
        Ok(Ok(0)) => "eof",
        Err(mpsc::RecvTimeoutError::Timeout) => {
            // A late-starting reader may not have entered ReadFile at the deadline.
            while !reader.is_finished() {
                // SAFETY: the join handle keeps this specific reader thread handle alive.
                if unsafe { CancelSynchronousIo(reader.as_raw_handle()) } != 0 {
                    break;
                }
                thread::sleep(Duration::from_millis(1));
            }
            let error = rx.recv().unwrap().unwrap_err();
            assert_eq!(error.raw_os_error(), Some(ERROR_OPERATION_ABORTED as i32));
            "idle"
        }
        result => panic!("unexpected input: {result:?}"),
    };
    reader.join().unwrap();
    println!("joined:{reason}");
}

#[test]
fn stdio_exit() {
    if std::env::var_os("POLYKEEL_SPIKE_D").is_some() {
        supervise_stdin();
        return;
    }
    for reason in ["eof", "idle"] {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "stdio_exit", "--nocapture"])
            .env("POLYKEEL_SPIKE_D", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let start = Instant::now();
        let mut writer = child.stdin.take();
        if reason == "eof" {
            drop(writer.take());
        }
        while child.try_wait().unwrap().is_none() {
            if start.elapsed() > Duration::from_secs(5) {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("child hung on {reason}");
            }
            thread::sleep(Duration::from_millis(2));
        }
        let elapsed = start.elapsed();
        drop(writer);
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains(&format!("joined:{reason}")));
        if reason == "idle" {
            assert!(elapsed >= IDLE);
        }
        println!(
            "D {reason}: {elapsed:.3?} exit={:?}, stdin reader joined",
            output.status.code()
        );
    }
}
