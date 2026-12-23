//! §12.7, §12.8: a `break` or `continue` followed, in the body of the same
//! loop, by a nested loop with constant bounds. The compiler unrolls the
//! nested loop; its empty jump lists stayed on the stack and the enclosing
//! loop took them for its own, so its jumps kept the placeholder target and
//! went to the start of the subroutine: the call never returned, or ran its
//! first statements again. Each `T` line is Verilator 5.046's output, which
//! xezim also gives with method compilation off.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LINES: &[&str] = &[
    "T0 00 b0 00 b0 | 00020000 00020000 000003e8 | 00000000 00000000 04000102 00001fdc | 1 00000000 | 00000003 00000000",
    "T1 41 25 41 25 | 00060132 00060132 000007d6 | 0000000a 02000000 06000308 000023f4 | 2 00000000 | 00000003 00000300",
    "T2 91 85 91 85 | 00060132 00060132 00000bbe | 0000000a 04000102 08000610 00002712 | 3 04050607 | 0000000c 00000300",
    "T3 a2 9a a2 9a | 000a026a 000a026a 00000fb8 | 0000001c 04000102 0a000a1a 00002b36 | 4 06070809 | 00000018 00000c00",
    "T4 a3 be a3 be | 000a026a 000a026a 000013b8 | 00000032 06000308 0c000f26 00002f60 | 5 08090a0b | 00000018 00001800",
];

fn run(compile_methods: bool) -> String {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/misc/unrolled_loop_after_jump.sv");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--no-cache", "-s", "top"]).arg(&source);
    if !compile_methods {
        cmd.env("XEZIM_COMPILE_METHODS", "0");
    }
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("run xezim");
    let start = Instant::now();
    while child.try_wait().expect("wait for xezim").is_none() {
        if start.elapsed() > Duration::from_secs(60) {
            child.kill().ok();
            child.wait().ok();
            panic!("the simulation did not end (method compilation: {compile_methods})");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().expect("read xezim's output");
    assert!(out.status.success(), "simulation failed");
    String::from_utf8_lossy(&out.stdout).to_string()
}

#[test]
fn outer_jumps_keep_their_targets_beside_an_unrolled_loop() {
    for compile_methods in [true, false] {
        let text = run(compile_methods);
        let t: Vec<&str> = text.lines().filter(|l| l.starts_with('T')).collect();
        assert_eq!(t, LINES, "method compilation: {compile_methods}");
    }
}
