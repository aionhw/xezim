//! Test fixtures: small dumps made by running the real `xezim`, so the window tests run
//! the same everywhere and never skip silently. Needs a built `xezim`: it is looked for in
//! `$XEZIM_BIN`, `../target/release/xezim`, `../target/debug/xezim`, then on `PATH`.
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Once, OnceLock};

/// A clocked 8-bit counter `t.cnt` and `t.clk`: `cnt` changes at 5, 15, 25, ... ns.
pub const COUNTER: &str = "module t; reg clk=0; reg [7:0] cnt=0; always #5 clk=~clk; \
    always @(posedge clk) cnt<=cnt+1; initial begin #100 $finish; end endmodule\n";

/// `tb` with two instances `u1`, `u2` of `leaf`.
pub const HIERARCHY: &str = "module leaf(input logic clk); logic [1:0] q = 0; \
    always @(posedge clk) q <= q + 1; endmodule\n\
    module tb; logic clk = 0; always #5 clk = ~clk; leaf u1(.clk(clk)); leaf u2(.clk(clk)); \
    initial #40 $finish; endmodule\n";

/// A 4-bit signal that goes unknown at 5 and high-impedance at 15.
const UNKNOWN: &str = "module t; reg [3:0] a = 0; initial begin #5 a = 4'bxx01; #5 a = 4'b0011; \
    #5 a = 4'bzzzz; #5 $finish; end endmodule\n";

/// A clock that toggles every tick for 20000 ticks: far denser than a pixel once the whole
/// run is in view.
const FAST: &str = "module t; reg clk=0; reg [7:0] cnt=0; always #1 clk=~clk; \
    always @(posedge clk) cnt<=cnt+1; initial #20000 $finish; endmodule\n";

/// A counter that runs for a very long time, so its dump keeps growing.
const LONG: &str = "module t; reg clk=0; reg [31:0] cnt=0; always #5 clk=~clk; \
    always @(posedge clk) cnt<=cnt+1; initial begin #2000000000 $finish; end endmodule\n";

pub fn xezim() -> PathBuf {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut tried = vec![];
    if let Some(p) = std::env::var_os("XEZIM_BIN") {
        tried.push(PathBuf::from(p));
    }
    tried.push(here.join("../target/release/xezim"));
    tried.push(here.join("../target/debug/xezim"));
    if let Some(p) = tried.iter().find(|p| p.is_file()) {
        return p.clone();
    }
    // On PATH?
    if Command::new("xezim")
        .arg("-V")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
    {
        return "xezim".into();
    }
    panic!(
        "these tests run the real simulator to make their dumps, and no xezim was found.\n\
         Build it (`cargo build --release` in the repository root) or set XEZIM_BIN. Looked in {tried:?} and on PATH."
    );
}

/// Where the fixtures go: under the crate's own `target/` (removed by `cargo clean`, and not
/// in `/tmp`, which can be a small RAM disk). Folders left by earlier runs are removed.
fn fixture_dir(tag: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-fixtures");
    static PRUNE: Once = Once::new();
    PRUNE.call_once(|| {
        let hour = std::time::Duration::from_secs(3600);
        for e in std::fs::read_dir(&root).into_iter().flatten().flatten() {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > hour);
            if old {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    });
    let dir = root.join(format!("{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make(tag: &str, src: &str) -> String {
    let dir = fixture_dir(tag);
    let (sv, fst) = (dir.join("d.sv"), dir.join("d.fst"));
    std::fs::write(&sv, src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&dir)
        .args(["--no-cache", "--fst"])
        .arg(&fst)
        .arg(&sv)
        .output()
        .expect("cannot run xezim");
    assert!(
        out.status.success(),
        "xezim failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    fst.to_string_lossy().into_owned()
}

/// The counter dump (`t.cnt`, `t.clk`), made once per test run.
pub fn dump() -> String {
    static D: OnceLock<String> = OnceLock::new();
    D.get_or_init(|| make("counter", COUNTER)).clone()
}

/// Two assertion failures (one with its own message), a cover that never matches, a
/// covergroup, and code to cover.
const ASSERTS: &str = r#"module t;
  reg clk = 0; reg [3:0] a = 0; reg [1:0] op = 0;
  always #5 clk = ~clk;
  always @(posedge clk) a <= a + 1;
  p_five: assert property (@(posedge clk) a != 4'd5) else $error("a hit five");
  p_ok: assert property (@(posedge clk) a < 4'd15);
  c_big: cover property (@(posedge clk) a == 4'd9);
  c_never: cover property (@(posedge clk) a == 4'd15 && op == 2'd3);
  covergroup cg @(posedge clk); coverpoint a { bins lo = {[0:7]}; bins hi = {[8:15]}; } endgroup
  cg cg_i = new;
  always @(posedge clk) begin
    assert (a != 4'd7);
    if (op == 2'd3) op <= 0;
  end
  initial #120 $finish;
endmodule
"#;

/// A 128-bit and a 4-bit signal, for the hover box.
const WIDE: &str = "module t; reg [127:0] w = 0; reg [3:0] n = 0; initial begin #5 w = 128'hdeadbeef; \
    n = 4'h9; #5 $finish; end endmodule\n";

/// The wide-bus dump, made once per test run.
pub fn wide_dump() -> String {
    static D: OnceLock<String> = OnceLock::new();
    D.get_or_init(|| make("wide", WIDE)).clone()
}

/// Run the assertion design with code coverage: the results file, and what it printed.
pub fn assert_run() -> (String, String) {
    static D: OnceLock<(String, String)> = OnceLock::new();
    D.get_or_init(|| {
        let dir = fixture_dir("asserts");
        let (sv, json) = (dir.join("d.sv"), dir.join("cov.json"));
        std::fs::write(&sv, ASSERTS).unwrap();
        let out = Command::new(xezim())
            .current_dir(&dir)
            .env("XEZIM_COV_DB", &json)
            .args(["--no-cache", "--code-coverage"])
            .arg(&sv)
            .output()
            .expect("cannot run xezim");
        assert!(
            out.status.success(),
            "xezim failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        (
            json.to_string_lossy().into_owned(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    })
    .clone()
}

/// The unknown-value dump, made once per test run.
pub fn unknown_dump() -> String {
    static D: OnceLock<String> = OnceLock::new();
    D.get_or_init(|| make("unknown", UNKNOWN)).clone()
}

/// The fast-clock dump, made once per test run.
pub fn dense_dump() -> String {
    static D: OnceLock<String> = OnceLock::new();
    D.get_or_init(|| make("dense", FAST)).clone()
}

/// The `tb` / `leaf` dump, made once per test run.
pub fn units_dump() -> String {
    static D: OnceLock<String> = OnceLock::new();
    D.get_or_init(|| {
        let p = make("hier", HIERARCHY);
        assert!(
            crate::model::Wave::open(&p).unwrap().has_units(),
            "the xezim used here ({}) writes no design units: rebuild it from this branch \
             (`cargo build --release` in the repository root) or set XEZIM_BIN",
            xezim().display()
        );
        p
    })
    .clone()
}

/// A design that runs for a very long time, for tests that start the simulation themselves.
pub fn long_design() -> String {
    let sv = fixture_dir("restart").join("d.sv");
    std::fs::write(&sv, LONG).unwrap();
    sv.to_string_lossy().into_owned()
}

/// A running simulation that is killed when this goes out of scope, on every exit path
/// (a failed assertion included), so a red test never leaves a simulator running.
pub struct Sim(Child);

impl Drop for Sim {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A dump that is still being written: the simulation runs (and flushes often) until the
/// returned child is killed.
pub fn live_dump() -> (Sim, String) {
    let dir = fixture_dir("live");
    let (sv, fst) = (dir.join("d.sv"), dir.join("d.fst"));
    std::fs::write(&sv, LONG).unwrap();
    let sim = Sim(Command::new(xezim())
        .current_dir(&dir)
        .env("XEZIM_FST_FLUSH_SECS", "0.25")
        .args(["--no-cache", "--fst"])
        .arg(&fst)
        .arg(&sv)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("cannot run xezim"));
    // Wait for a readable file (the header is written when the dump opens).
    let t = std::time::Instant::now();
    while crate::model::Wave::open(&fst.to_string_lossy()).is_err() {
        assert!(
            t.elapsed().as_secs() < 30,
            "the live dump never became readable"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    (sim, fst.to_string_lossy().into_owned())
}
