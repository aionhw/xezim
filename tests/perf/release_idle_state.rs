//! §10.6.1, §10.6.2: the state behind the at-once return of a `release` or
//! `deassign` while no override is active (`overrides_idle`). The check
//! reads the override tables themselves, so it follows every way an
//! override starts or ends: an index with side effects still runs once per
//! idle release, in a task compiled or interpreted; a checkpoint restores
//! the overrides active when it was saved; a force made through VPI counts
//! as an override; the release right after the last override ends
//! returns at once without touching the values; and a release takes its
//! indices once and in order, as its force took them, when one of them
//! changes a variable another reads or forces something. The values are those a
//! release gives that always resolves its target, with each index run once,
//! when the statement runs (§10.6.2). The
//! `[PROF]` counters (`XEZIM_PROFILE_TIMING=1`) count the releases that
//! returned at once and those that resolved their target.
use std::path::{Path, PathBuf};
use std::process::Command;

/// A fresh directory for one run.
fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xezim_idle_release_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    dir
}

/// Run xezim on `design.sv` in `dir` with `args` and `envs`; stdout and
/// stderr.
fn xezim(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top", "design.sv"])
        .args(args)
        .current_dir(dir)
        .env("XEZIM_PROFILE_TIMING", "1")
        .envs(envs.iter().copied())
        .output()
        .expect("run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

/// Simulate `design` once.
fn simulate(design: &str, tag: &str, envs: &[(&str, &str)]) -> String {
    let dir = scratch(tag);
    std::fs::write(dir.join("design.sv"), design).expect("write design");
    let text = xezim(&dir, &[], envs);
    let _ = std::fs::remove_dir_all(&dir);
    text
}

/// The `T| ` lines.
fn lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("T| ")).collect()
}

/// `release_noop_skips`, `release_target_walks` and `release_index_evals`.
fn release_counts(text: &str) -> (u64, u64, u64) {
    let line = text
        .lines()
        .find(|l| l.starts_with("[PROF] release_noop_skips="))
        .unwrap_or_else(|| panic!("missing the release counters:\n{text}"));
    let count = |key: &str| -> u64 {
        line.split_whitespace()
            .find_map(|w| w.strip_prefix(key))
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("missing {key} in {line}"))
    };
    (
        count("release_noop_skips="),
        count("release_target_walks="),
        count("release_index_evals="),
    )
}

const TASK: &str = r#"
`timescale 1ns/1ns
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [3:0] x = 4'h5;
  wire [3:0] n = x;
  int j = 0, calls = 0, idle = 0;
  function automatic int f();
    calls++;
    return 2;
  endfunction
  task automatic rel();
    release n[f()];
    release n[j++];
    idle++;
  endtask
  always @(posedge clk) rel();
  initial begin
    #100 $display("T| idle=%0d calls=%0d j=%0d n=%b", idle, calls, j, n);
    $finish;
  end
endmodule
"#;

/// An idle release in a task, with a call index and an increment index:
/// each runs once per release (10 clocks: `calls=10 j=10`), with the task
/// compiled and with every method interpreted (`XEZIM_COMPILE_METHODS=0`).
#[test]
fn idle_release_in_a_task_runs_its_side_effect_indices_once() {
    for (mode, envs) in [
        ("compiled", &[][..]),
        ("interpreted", &[("XEZIM_COMPILE_METHODS", "0")][..]),
    ] {
        let text = simulate(TASK, &format!("task_{mode}"), envs);
        assert_eq!(
            lines(&text),
            ["T| idle=10 calls=10 j=10 n=0101"],
            "{mode}: {text}"
        );
        assert_eq!(release_counts(&text), (20, 0, 20), "{mode}: {text}");
    }
}

const SAVED: &str = r#"
`timescale 1ns/1ns
module top;
  logic [3:0] a = 4'd3;
  wire [3:0] n = a;
  wire [3:0] w = a;
  logic [3:0] v = 4'd5, pv = 4'd0;
  initial begin
    #10 force n = 4'd7;
    force w[1] = 1'b0;
    force v = 4'd8;
    assign pv = a;
    #5 $display("T| t15 n=%0d w=%0d v=%0d pv=%0d", n, w, v, pv);
    #15 $display("T| t30 n=%0d w=%0d v=%0d pv=%0d", n, w, v, pv);
    release n;
    release w[1];
    release v;
    deassign pv;
    a = 4'd6;
    #1 $display("T| t31 n=%0d w=%0d v=%0d pv=%0d", n, w, v, pv);
    release n;
    release v;
    deassign pv;
    #1 $display("T| t32 n=%0d w=%0d v=%0d pv=%0d", n, w, v, pv);
    force n = 4'd1;
    #1 release n;
    #1 $display("T| t34 n=%0d", n);
    $finish;
  end
endmodule
"#;

/// A checkpoint saved while a net, a bit of a net and a variable are forced
/// and a procedural assign is active (time 15) restores them: the releases
/// after the restore resolve their targets, and the run prints what the
/// uninterrupted run prints. A checkpoint saved before any override (time
/// 0) restores an idle run that the later forces make busy again.
#[test]
fn a_restored_checkpoint_keeps_its_active_overrides() {
    let expected = [
        "T| t30 n=7 w=1 v=8 pv=3",
        "T| t31 n=6 w=6 v=8 pv=3",
        "T| t32 n=6 w=6 v=8 pv=3",
        "T| t34 n=6",
    ];
    let dir = scratch("saved");
    std::fs::write(dir.join("design.sv"), SAVED).expect("write design");
    let full = xezim(&dir, &[], &[]);
    assert_eq!(lines(&full)[0], "T| t15 n=7 w=1 v=8 pv=3", "{full}");
    assert_eq!(lines(&full)[1..], expected, "{full}");
    assert_eq!(release_counts(&full), (3, 5, 0), "{full}");
    for (at, when) in [("20ns", "at time 15"), ("5ns", "at time 0")] {
        let ck = dir.join(format!("ck_{at}"));
        let spec = format!("{at},{}", ck.display());
        let saved = xezim(&dir, &["--save-at", &spec], &[]);
        assert!(saved.contains(when), "{at}: {saved}");
        let restored = xezim(&dir, &["--restore", ck.to_str().unwrap()], &[]);
        assert!(restored.contains("restored"), "{at}: {restored}");
        let tail: Vec<&str> = lines(&restored)
            .into_iter()
            .filter(|l| !l.starts_with("T| t15"))
            .collect();
        assert_eq!(tail, expected, "{at}: {restored}");
        assert_eq!(release_counts(&restored), (3, 5, 0), "{at}: {restored}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

const VPI_SV: &str = r#"
`timescale 1ns/1ns
module top;
  import "DPI-C" context function void vpi_force_n_v();
  logic [3:0] a = 4'd3, b = 4'd9;
  wire [3:0] n = a;
  wire [3:0] m = b;
  logic [3:0] v = 4'd5;
  initial begin
    #1 vpi_force_n_v();
    #1 $display("T| forced n=%0d m=%0d v=%0d", n, m, v);
    release m;
    #1 $display("T| other released n=%0d m=%0d", n, m);
    release n;
    release v;
    #1 $display("T| released n=%0d v=%0d", n, v);
    release n;
    release v;
    a = 4'd4;
    #1 $display("T| idle n=%0d v=%0d", n, v);
    $finish;
  end
endmodule
"#;

const VPI_C: &str = r#"
#include "vpi_user.h"

static void force_int(const char *name, int value) {
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
    if (!h) {
        vpi_printf("VPI FAIL: missing %s\n", name);
        return;
    }
    s_vpi_value v = { .format = vpiIntVal, .value.integer = value };
    vpi_put_value(h, &v, NULL, vpiForceFlag);
    vpi_free_object(h);
}

void vpi_force_n_v(void) {
    force_int("top.n", 7);
    force_int("top.v", 8);
}
"#;

/// §38.34: a force that a DPI function makes through `vpi_put_value` is an
/// override like a `force` statement: while it holds, a release of
/// another net resolves its target and leaves the forced net alone, and
/// the release of the forced net gives it back to its driver. Once both
/// are released the next releases return at once; the variable keeps the
/// value forced on it (§10.6.2).
#[test]
fn a_force_through_vpi_makes_releases_resolve_their_targets() {
    let dir = scratch("vpi");
    std::fs::write(dir.join("design.sv"), VPI_SV).expect("write design");
    std::fs::write(dir.join("force.c"), VPI_C).expect("write C");
    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()));
    cc.args(["-shared", "-fPIC"]);
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-undefined,dynamic_lookup");
    }
    let built = cc
        .arg("-I")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("include"))
        .args(["force.c", "-o", "force.so"])
        .current_dir(&dir)
        .output()
        .expect("launch the C compiler");
    assert!(built.status.success(), "{built:?}");
    let text = xezim(&dir, &["--dpi-lib", "./force.so"], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!text.contains("VPI FAIL:"), "{text}");
    assert_eq!(
        lines(&text),
        [
            "T| forced n=7 m=9 v=8",
            "T| other released n=7 m=9",
            "T| released n=3 v=8",
            "T| idle n=4 v=8",
        ],
        "{text}"
    );
    assert_eq!(release_counts(&text), (2, 3, 0), "{text}");
}

const LAST: &str = r#"
`timescale 1ns/1ns
module top;
  logic [3:0] a = 4'd3;
  wire [3:0] n = a;
  logic [3:0] v = 4'd5, pv;
  initial begin
    force n = 4'd7;
    force v = 4'd8;
    #1 release n;
    release v;
    release n;
    release v;
    #1 $display("T| n=%0d v=%0d", n, v);
    a = 4'd4;
    #1 $display("T| n=%0d v=%0d", n, v);
    assign pv = a;
    #1 deassign pv;
    deassign pv;
    release pv;
    a = 4'd2;
    #1 $display("T| pv=%0d n=%0d", pv, n);
    v = 4'd1;
    #1 release v;
    $display("T| v=%0d", v);
    $finish;
  end
endmodule
"#;

/// The releases right after the last force ends, and the deassign and
/// release right after the last procedural assign ends, return at once:
/// the net already follows its driver, and the variables keep the values
/// the force and the assign left (§10.6.1, §10.6.2) until they are next
/// written.
#[test]
fn releases_right_after_the_last_override_return_at_once() {
    let text = simulate(LAST, "last", &[]);
    assert_eq!(
        lines(&text),
        ["T| n=3 v=8", "T| n=4 v=8", "T| pv=4 n=2", "T| v=1"],
        "{text}"
    );
    assert_eq!(release_counts(&text), (5, 3, 0), "{text}");
}

const ORDER: &str = r#"
module top;
  logic [3:0] a = 4'h0, b = 4'h0;
  wire [3:0] n = a, m = b;
  logic [3:0][3:0] c = '0;
  wire [3:0][3:0] p = c;
  logic [3:0] d = 4'h3;
  wire [3:0] q = d, w = d;
  int k, calls;
  function automatic int f();
    k++;
    return 2;
  endfunction
  function automatic int g();
    calls++;
    force q[1] = 1'b0;
    return 1;
  endfunction
  function automatic int h();
    calls++;
    force w = 4'hc;
    return 0;
  endfunction
  initial begin
    release q[g()];
    #1 $display("T| g q=%b calls=%0d", q, calls);
    release n[h()];
    #1 $display("T| h n=%b w=%h calls=%0d", n, w, calls);
    release w;
    k = 1;
    force {n[k], m[k++]} = 2'b11;
    #1 $display("T| cf n=%b m=%b k=%0d", n, m, k);
    k = 1;
    release {n[k], m[k++]};
    #1 $display("T| cr n=%b m=%b k=%0d", n, m, k);
    k = 1;
    force p[k][f()] = 1'b1;
    #1 $display("T| ef p=%h k=%0d", p, k);
    k = 1;
    release p[k][f()];
    #1 $display("T| er p=%h k=%0d", p, k);
    k = 1;
    force p[k][k++] = 1'b1;
    #1 $display("T| kf p=%h k=%0d", p, k);
    k = 1;
    release p[k][k++];
    #1 $display("T| kr p=%h k=%0d", p, k);
    k = 1;
    release {n[k], m[k++]};
    release n[k];
    #1 $display("T| idle n=%b m=%b k=%0d", n, m, k);
  end
endmodule
"#;

/// A release evaluates the indices of its target once and in order, as its
/// force did (§10.6.2, §11.4.1), when one index changes a variable that an
/// index before it reads (`{n[k], m[k++]}`, `p[k][f()]` with `f`
/// incrementing `k`, `p[k][k++]`): it lifts the bits the force held. An
/// index function that forces something while nothing is overridden runs
/// once, and the release then resolves its target: `release q[g()]` lifts
/// the bit `g` forced, and `release n[h()]` leaves the force `h` made on
/// `w`. The two releases at the end, with nothing overridden, return at
/// once; the first still increments `k`. The values are those a release
/// gives that always resolves its target.
#[test]
fn a_release_takes_its_indices_once_and_in_order() {
    let text = simulate(ORDER, "order", &[]);
    assert_eq!(
        lines(&text),
        [
            "T| g q=0011 calls=1",
            "T| h n=0000 w=c calls=2",
            "T| cf n=0010 m=0010 k=2",
            "T| cr n=0000 m=0000 k=2",
            "T| ef p=0040 k=2",
            "T| er p=0000 k=2",
            "T| kf p=0020 k=2",
            "T| kr p=0000 k=2",
            "T| idle n=0000 m=0000 k=2"
        ],
        "{text}"
    );
    assert_eq!(release_counts(&text), (2, 6, 6), "{text}");
}
