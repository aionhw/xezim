//! §12.7: a `for`, `while`, `do-while` or `forever` loop runs until its
//! condition ends (for `forever`, until a `break` or the end of the
//! simulation). The interpreter used to stop a `forever` after a hard-coded
//! 100,000 passes and cut `for`/`while`/`do-while` loops short (leaving the
//! top of a >10M-word cleared memory x). `XEZIM_LOOP_LIMIT` is now an opt-in
//! guard: off by default (unset or 0), a value of at least 1 caps the passes
//! and a trip ends the run with an error.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use xezim::simulate;

fn out_of(sim: &xezim::compiler::Simulator) -> String {
    sim.output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A `$size` whose dimension is a variable keeps the loop in the interpreter.
#[test]
fn hierarchical_size_bound_reaches_last_word() {
    const SRC: &str = r#"
module child;
  bit mem [10100];
endmodule
module top;
  child c ();
  longint n;
  int d = 1;
  initial begin
    n = 0;
    for (int unsigned i = 0; i < $size(c.mem, d); i++) begin
      c.mem[i] = 1'b1;
      n++;
    end
    $display("N %0d last=%b", n, c.mem[10099]);
  end
endmodule
"#;
    let out = out_of(&simulate(SRC, 10).expect("sim"));
    assert!(out.contains("N 10100 last=1"), "{out}");
}

/// A scratch directory this test creates itself, readable by its owner only,
/// and removed when dropped. `DirBuilder::create` (not `create_dir_all`)
/// fails on a path that already exists, so a directory or link someone else
/// made in the shared temporary directory is never written through.
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new() -> Self {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        loop {
            let dir = std::env::temp_dir().join(format!(
                "xezim_loop_limit_{}_{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            match builder.create(&dir) {
                Ok(()) => return Self(dir),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("create {}: {e}", dir.display()),
            }
        }
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run_with_limit(src: &str, limit: &str) -> (bool, String) {
    run_with_limit_to(src, Some(limit))
}


/// `FIT` is a loop of exactly the limit's passes, which must end; `OVER` is
/// a loop of the same kind one pass longer, which must trip the guard.
const GUARDED: &str = r#"
module child;
  bit mem [1000];
  bit big [1001];
endmodule
module top;
  child c ();
  int n, k, d = 1;
  initial begin
    n = 0;
    FIT
    $display("A done %0d", n);
    k = 0;
    OVER
    $display("B done %0d", k);
  end
endmodule
"#;

#[test]
fn opt_in_guard_ends_the_run_with_an_error() {
    let cases = [
        (
            "for",
            "for (int unsigned i = 0; i < $size(c.mem, d); i++) n++;",
            "for (int unsigned i = 0; i < $size(c.big, d); i++) k++;",
        ),
        (
            "while",
            "while (n < $size(c.mem, d)) n++;",
            "while (k < $size(c.big, d)) k++;",
        ),
        (
            "do-while",
            "do n++; while (n < $size(c.mem, d));",
            "do k++; while (k < $size(c.big, d));",
        ),
    ];
    for (kind, fit, over) in cases {
        let src = GUARDED.replace("FIT", fit).replace("OVER", over);
        let (ok, out) = run_with_limit(&src, "1000");
        assert!(
            out.contains("A done 1000"),
            "{kind}: a loop of exactly the limit ends\n{out}"
        );
        assert!(
            out.contains(&format!("a `{kind}` loop")) && out.contains("XEZIM_LOOP_LIMIT=1000"),
            "{kind}: names the loop and the limit\n{out}"
        );
        assert!(
            !out.contains("B done"),
            "{kind}: nothing runs after the cut loop\n{out}"
        );
        assert!(!ok, "{kind}: the run fails\n{out}");
    }
}

/// A `forever` has no condition to size against, so the loop-limit guard and
/// the lack of any hard-coded cap are exercised with the loop inside a cold
/// (interpreted) task, where the interpreter's `Forever` arm runs. The task
/// must end with a real control break; the value it breaks at is the lever
/// for the reported location.
#[test]
fn forever_runs_past_the_old_cap_and_guards_when_opted_in() {
    // Naturally ends at 150000, past the old hard-coded 100000-pass cut.
    let natural = r#"
module top;
  int last = 0;
  task automatic runit();
    int n = 0;
    forever begin
      n++;
      last = n;
      if (n == 150000) break;
    end
  endtask
  initial begin
    runit();
    $display("N %0d", last);
  end
endmodule
"#;
    // Default: no limit (the 100000 cap is gone) — runs to its natural end.
    let (ok, out) = run_with_limit_to(natural, None);
    assert!(ok && out.contains("N 150000"), "no cap: {out}");

    // Opt-in guard: trips before an over-limit forever can break.
    let over = r#"
module top;
  int last = 0;
  task automatic runit();
    int n = 0;
    forever begin
      n++;
      last = n;
      if (n == 5000) break;
    end
  endtask
  initial begin
    runit();
    $display("OVER DONE %0d", last);
  end
endmodule
"#;
    let (ok, out) = run_with_limit_to(over, Some("2000"));
    assert!(
        out.contains("a `forever` loop") && out.contains("XEZIM_LOOP_LIMIT=2000"),
        "names the loop and the limit: {out}"
    );
    assert!(!out.contains("OVER DONE"), "nothing runs after the cut loop: {out}");
    assert!(!ok, "the run fails: {out}");

    // A forever that breaks at exactly the limit ends cleanly.
    let fit = r#"
module top;
  int last = 0;
  task automatic runit();
    int n = 0;
    forever begin
      n++;
      last = n;
      if (n == 1000) break;
    end
  endtask
  initial begin
    runit();
    $display("FIT DONE %0d", last);
  end
endmodule
"#;
    let (ok, out) = run_with_limit_to(fit, Some("1000"));
    assert!(ok && out.contains("FIT DONE 1000"), "a loop of exactly the limit ends: {out}");

    // An explicit 0 disables the guard: a loop that would trip a positive
    // limit runs to its natural end instead.
    let (ok, out) = run_with_limit_to(over, Some("0"));
    assert!(ok && out.contains("OVER DONE 5000"), "0 disables the guard: {out}");
}

/// Like `run_with_limit` but with an optional limit; `None` leaves the env
/// var unset (guard off by default).
fn run_with_limit_to(src: &str, limit: Option<&str>) -> (bool, String) {
    let dir = ScratchDir::new();
    let sv_path = dir.0.join("top.sv");
    std::fs::write(&sv_path, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    if let Some(l) = limit {
        cmd.env("XEZIM_LOOP_LIMIT", l);
    }
    let out = cmd
        .arg("--no-cache")
        .arg("-s")
        .arg("top")
        .arg(&sv_path)
        .output()
        .expect("failed to run xezim");
    let mut s = String::from_utf8_lossy(&out.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.success(), s)
}
