//! `--control <socket>`: run control for the xezim-wave console.
//!
//! The simulator waits for one client before time 0, stops at the end of a
//! time slot (the safe point `--save-at` uses, IEEE 1800-2023 §21.7.1 /
//! Annex D `$save`) to take `run`, `time` and `examine`, and says `finished`
//! at the end. Time slots between stops are unchanged, so `examine` after
//! `run 30` sees the state at the end of the last slot at or before 30.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SRC: &str = "module t; reg clk = 0; reg [7:0] cnt = 0; always #5 clk = ~clk;\n\
    always @(posedge clk) cnt <= cnt + 1; initial #100 $finish; endmodule\n";

fn scratch(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_control_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct Client(BufReader<UnixStream>);

impl Client {
    fn connect(sock: &std::path::Path) -> Client {
        let t = Instant::now();
        loop {
            match UnixStream::connect(sock) {
                Ok(s) => return Client(BufReader::new(s)),
                Err(e) if t.elapsed() > Duration::from_secs(30) => panic!("connect: {e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }
    fn line(&mut self) -> String {
        let mut l = String::new();
        self.0.read_line(&mut l).unwrap();
        l.trim().to_string()
    }
    fn ask(&mut self, cmd: &str) -> String {
        writeln!(self.0.get_mut(), "{cmd}").unwrap();
        self.line()
    }
}

#[test]
fn pauses_runs_examines_and_finishes() {
    let dir = scratch("proto");
    let (sv, sock) = (dir.join("t.sv"), dir.join("c.sock"));
    std::fs::write(&sv, SRC).unwrap();
    let mut sim = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--control"])
        .arg(&sock)
        .arg(&sv)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut c = Client::connect(&sock);
    assert_eq!(c.line(), "paused 0");
    assert_eq!(c.ask("run 1"), "paused 0");
    assert_eq!(c.ask("run 0"), "paused 0");
    assert_eq!(c.ask("run 30"), "paused 30");
    assert_eq!(c.ask("run 4"), "paused 30");
    assert_eq!(c.ask("time"), "time 30");
    // posedges at 5, 15, 25: three increments.
    assert_eq!(c.ask("examine cnt"), "value cnt 00000011");
    assert_eq!(
        c.ask("examine t.cnt"),
        "value t.cnt 00000011",
        "the dump's top-module prefix is accepted"
    );
    assert!(c.ask("examine nosuch").starts_with("error"));
    assert!(
        c.ask("examine other.cnt").starts_with("error"),
        "a wrong scope must not land on another signal"
    );
    assert_eq!(c.ask("run -all"), "finished 100");
    assert!(sim.wait().unwrap().success());
}

#[test]
fn control_never_deletes_a_regular_file() {
    let dir = scratch("keep");
    let (sv, keep) = (dir.join("t.sv"), dir.join("results.log"));
    std::fs::write(&sv, SRC).unwrap();
    std::fs::write(&keep, "precious").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--control"])
        .arg(&keep)
        .arg(&sv)
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "must refuse a path that is not a socket"
    );
    assert_eq!(std::fs::read_to_string(&keep).unwrap(), "precious");
}

#[test]
fn control_does_not_replace_an_existing_listener() {
    let dir = scratch("listener");
    let (sv, sock) = (dir.join("t.sv"), dir.join("c.sock"));
    std::fs::write(&sv, SRC).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let mut simulator = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--control"])
        .arg(&sock)
        .arg(&sv)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let status = loop {
        if let Some(status) = simulator.try_wait().unwrap() {
            break status;
        }
        if start.elapsed() >= Duration::from_secs(10) {
            let _ = simulator.kill();
            let _ = simulator.wait();
            panic!("existing socket path was not rejected");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(status.code(), Some(1));
    let client = UnixStream::connect(&sock).unwrap();
    let _accepted = listener.accept().unwrap();
    drop(client);
}
