//! §13.4, §23.6, §23.8: a module-scope helper function reads and writes the
//! variables of its own instance, and calls the subroutines of a child
//! instance, while it runs as compiled bytecode. The free-function tier
//! declined every bare name of such a body (`free_fn_pkg_variable`), so a
//! helper called on every event ran statement by statement through the
//! interpreter, slower than not compiling it at all. Elaboration spells the
//! helper's own variables with its instance path, which names the signal
//! exactly; those now compile. A package function's names, and the names of
//! a helper of a top-level module (left unqualified), keep the refusal.
//! Expected T| lines are the reference simulator's.
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static RUNS: AtomicUsize = AtomicUsize::new(0);

fn run(design: &str, top: &str, envs: &[(&str, &str)]) -> String {
    let n = RUNS.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("xezim_module_helper_{}_{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, design).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args([
        "--simulate",
        "-s",
        top,
        path.to_str().unwrap(),
        "--no-cache",
    ])
    .env_remove("XEZIM_METHOD_CACHE")
    .env_remove("XEZIM_COMPILE_METHODS")
    .env_remove("XEZIM_FALLBACK_SITES");
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

/// Whether a `[FALLBACK]` trace line names exactly `scope`.
fn names_scope(line: &str, scope: &str) -> bool {
    line.starts_with("[FALLBACK]")
        && line
            .split_whitespace()
            .any(|w| w.strip_prefix("scope=") == Some(scope))
}

fn t_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("T|")).collect()
}

/// Two instances of a module whose helper updates the instance's own
/// counters and array, called through an expression on every clock edge
/// (so it takes the free-function tier, not the inliner), next to a top
/// module that declares variables of the same names. A helper in a child
/// instance also calls its own child's helper hierarchically.
const OWN_STATE: &str = r#"
module leaf #(parameter int K = 1);
  int cnt;
  int last;
  int hist [4];
  int seq;
  function automatic int bump(input int d);
    cnt = cnt + d * K;
    last = d;
    hist[seq % 4] = d;
    seq++;
    return cnt;
  endfunction
endmodule
module mid;
  int calls;
  leaf #(5) c ();
  function automatic int pass(input int d);
    calls = calls + 1;
    return c.bump(d) + calls;
  endfunction
endmodule
module top;
  int cnt;
  int last;
  int seq;
  leaf #(1) a ();
  leaf #(3) b ();
  mid m ();
  leaf #(10) c (); // Same leaf name as m.c must not capture its call.
  logic clk = 0;
  int t, ra, rb, rm;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    t++;
    ra = a.bump(t) + 1;
    rb = b.bump(t + 100) - 1;
    rm = m.pass(t);
    cnt = cnt + 1;
    if (t == 300) begin
      $display("T|a cnt=%0d last=%0d seq=%0d h1=%0d", a.cnt, a.last, a.seq, a.hist[1]);
      $display("T|b cnt=%0d last=%0d seq=%0d h2=%0d", b.cnt, b.last, b.seq, b.hist[2]);
      $display("T|m calls=%0d c.cnt=%0d c.seq=%0d", m.calls, m.c.cnt, m.c.seq);
      $display("T|top cnt=%0d last=%0d seq=%0d ra=%0d rb=%0d rm=%0d", cnt, last, seq, ra, rb, rm);
      $finish;
    end
  end
endmodule
"#;

const OWN_STATE_EXPECTED: [&str; 4] = [
    "T|a cnt=45150 last=300 seq=300 h1=298",
    "T|b cnt=225450 last=400 seq=300 h2=399",
    "T|m calls=300 c.cnt=225750 c.seq=300",
    "T|top cnt=300 last=0 seq=0 ra=45151 rb=225449 rm=226050",
];

#[test]
fn module_helper_own_state_compiles() {
    let tier = [("XEZIM_METHOD_TIER", "0")];
    let interpreted = run(OWN_STATE, "top", &[("XEZIM_COMPILE_METHODS", "0")]);
    assert_eq!(t_lines(&interpreted), OWN_STATE_EXPECTED, "{interpreted}");
    let compiled = run(OWN_STATE, "top", &tier);
    assert_eq!(t_lines(&compiled), OWN_STATE_EXPECTED, "{compiled}");
    let traced = run(OWN_STATE, "top", &[tier[0], ("XEZIM_FALLBACK_SITES", "1")]);
    assert_eq!(t_lines(&traced), OWN_STATE_EXPECTED, "{traced}");
    for helper in ["a.bump", "b.bump", "m.pass", "m.c.bump"] {
        let scope = format!("__free_fn__.{helper}");
        let mut lines = traced.lines().filter(|l| names_scope(l, &scope));
        assert!(
            lines.clone().any(|l| l.contains("runs-compiled")),
            "{helper} must run compiled:\n{traced}"
        );
        assert!(
            lines.all(|l| l.contains("runs-compiled")),
            "{helper} must run with no interpreter fallback:\n{traced}"
        );
    }
}

/// §20.3: `$realtime` in a subroutine scales to the module that declares it.
/// A helper's hierarchical call into an instance with another timescale runs
/// the callee on the callee's timescale, compiled or not.
const TIMESCALES: &str = r#"
`timescale 1ns/1ps
module slowclk;
  int hits;
  function automatic int stamp(input int d);
    hits = hits + d;
    return int'($realtime * 10.0);
  endfunction
endmodule
`timescale 1ps/1ps
module wrap;
  int seen;
  slowclk s ();
  function automatic int ask(input int d);
    seen = seen + 1;
    return s.stamp(d) + int'($realtime);
  endfunction
endmodule
`timescale 1ps/1ps
module top;
  wrap w ();
  logic clk = 0;
  int t, r;
  always #2500 clk = ~clk;
  always @(posedge clk) begin
    t++;
    r = w.ask(t);
    if (t == 40) begin
      $display("T|r=%0d seen=%0d hits=%0d", r, w.seen, w.s.hits);
      $finish;
    end
  end
endmodule
"#;

const TIMESCALES_EXPECTED: [&str; 1] = ["T|r=199475 seen=40 hits=820"];

#[test]
fn module_helper_hierarchical_call_keeps_callee_timescale() {
    let interpreted = run(TIMESCALES, "top", &[("XEZIM_COMPILE_METHODS", "0")]);
    assert_eq!(t_lines(&interpreted), TIMESCALES_EXPECTED, "{interpreted}");
    let traced = run(
        TIMESCALES,
        "top",
        &[("XEZIM_METHOD_TIER", "0"), ("XEZIM_FALLBACK_SITES", "1")],
    );
    assert_eq!(t_lines(&traced), TIMESCALES_EXPECTED, "{traced}");
    assert!(
        traced
            .lines()
            .any(|l| l.contains("runs-compiled") && names_scope(l, "__free_fn__.w.ask")),
        "the helper must run compiled:\n{traced}"
    );
    assert!(
        !traced.contains("reason=Expr_Call_func_not_single_ident"),
        "the hierarchical call must compile:\n{traced}"
    );
}

/// §26.3: a package function's bare names are the package's, even where the
/// calling module declares variables of the same names, and a helper of a
/// top-level module is left unqualified by elaboration: both keep the
/// free-function refusal and read the right storage.
const STAYS_REFUSED: &str = r#"
package p;
  int total;
  int last;
  function automatic int add(input int d);
    total = total + d;
    last = d;
    return total;
  endfunction
endpackage
module inst;
  int total;
  int last;
  function automatic int both(input int d);
    total = total + 2 * d;
    last = p::add(d);
    return total + last;
  endfunction
endmodule
module top;
  int total;
  int last;
  inst u ();
  function automatic int mine(input int d);
    total = total + 3 * d;
    last = d;
    return total;
  endfunction
  logic clk = 0;
  int t, r1, r2;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    t++;
    r1 = u.both(t);
    // Use hierarchical dispatch to exercise the free-function guard even
    // when the caller can inline a direct call to mine.
    r2 = top.mine(t);
    if (t == 200) begin
      $display("T|p total=%0d last=%0d", p::total, p::last);
      $display("T|u total=%0d last=%0d r1=%0d", u.total, u.last, r1);
      $display("T|top total=%0d last=%0d r2=%0d", total, last, r2);
      $finish;
    end
  end
endmodule
"#;

const STAYS_REFUSED_EXPECTED: [&str; 3] = [
    "T|p total=20100 last=200",
    "T|u total=40200 last=20100 r1=60300",
    "T|top total=60300 last=200 r2=60300",
];

#[test]
fn package_and_top_level_names_keep_the_refusal() {
    let interpreted = run(STAYS_REFUSED, "top", &[("XEZIM_COMPILE_METHODS", "0")]);
    assert_eq!(
        t_lines(&interpreted),
        STAYS_REFUSED_EXPECTED,
        "{interpreted}"
    );
    let traced = run(
        STAYS_REFUSED,
        "top",
        &[("XEZIM_METHOD_TIER", "0"), ("XEZIM_FALLBACK_SITES", "1")],
    );
    assert_eq!(t_lines(&traced), STAYS_REFUSED_EXPECTED, "{traced}");
    // The package function and the top-level helper still decline their
    // bare names; the instance helper compiles its own.
    for scope in ["__free_fn__p.add", "__free_fn__.mine"] {
        assert!(
            traced
                .lines()
                .any(|l| l.contains("reason=free_fn_pkg_variable") && names_scope(l, scope)),
            "{scope} must keep declining its bare names:\n{traced}"
        );
    }
    assert!(
        traced
            .lines()
            .any(|l| l.contains("runs-compiled") && names_scope(l, "__free_fn__.u.both")),
        "u.both reads its own instance's variables as signals:\n{traced}"
    );
    assert!(
        !traced
            .lines()
            .any(|l| l.contains("reason=free_fn_pkg_variable")
                && names_scope(l, "__free_fn__.u.both")),
        "u.both reads its own instance's variables as signals:\n{traced}"
    );
}
