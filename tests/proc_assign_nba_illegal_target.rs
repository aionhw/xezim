//! §6.21.2 / §10.4.2 (#1872 P1 item 11): an NBA lvalue whose root is an
//! AUTOMATIC variable holding frame-local value storage is rejected at
//! elaboration — `lhs <= v` when `lhs` is the automatic object itself, a
//! selected element of a fixed packed/unpacked automatic array, or an element
//! of a concatenation of such values. IEEE 1800-2023 §6.21.2: "It shall be
//! illegal to make nonblocking assignments to automatic variables."
//!
//! Three automatic forms are deliberately NOT rejected, matching the reference
//! simulator and xezim's context-NBA machinery (which commits the write during
//! the NBA region even after the declaring frame has returned, rather than as
//! an immediate frame-local blocking write):
//!   - a MEMBER of an automatic aggregate (`s.f <= 1`, `s.v[i] <= v`) — the
//!     reference accepts these and the write lands on the member;
//!   - an element of an automatic DYNAMICALLY-SIZED collection (`da[0]`,
//!     `q[0]`, `aa[k]`) — heap-backed, committed by the context-NBA rename.
//!     (The reference simulator rejects these only via its unrelated
//!     "not currently supported" vlog-60 limitation, not §6.21.)
//!
//! Acceptance lines validated byte-for-byte against the reference simulator.

use std::path::PathBuf;
use std::process::Command;

use xezim::simulate;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "xezim_nba_illtarget_{}_{}",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(tag: &str, src: &str) -> Vec<String> {
    let d = scratch(tag);
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    s.lines()
        .filter(|l| l.trim_start().starts_with("R|"))
        .map(|l| l.trim_start().trim_start_matches("R|").trim().to_string())
        .collect()
}

#[track_caller]
fn rejects(src: &str, needle: &str) {
    let msg = simulate(src, 10).err().unwrap_or_else(|| {
        panic!("expected elaboration error containing '{needle}', but simulation succeeded")
    });
    assert!(
        msg.contains(needle),
        "expected error containing '{needle}', got: {msg}"
    );
}

const NONBLOCKING: &str = "cannot be written by a nonblocking assignment";

#[test]
fn bare_automatic_scalar_nba_rejected() {
    rejects(
        "module top;
  function automatic void f(); int av; av <= 3; endfunction
  initial begin f(); #1 $display(\"done\"); end
endmodule",
        NONBLOCKING,
    );
}

#[test]
fn automatic_fixed_array_element_nba_rejected() {
    rejects(
        "module top;
  function automatic void f(); int av[4]; av[0] <= 3; endfunction
  initial begin f(); #1 $display(\"done\"); end
endmodule",
        NONBLOCKING,
    );
}

#[test]
fn concat_of_automatic_values_nba_rejected() {
    let src = "module top;
  function automatic void f(); int av; int x; {av, x} <= 2'b11; endfunction
  initial begin f(); #1 $display(\"done\"); end
endmodule";
    rejects(src, NONBLOCKING);
}

#[test]
fn automatic_struct_value_nba_rejected() {
    // A whole automatic struct is frame-local value storage; the reference
    // rejects it under §6.21 (it accepts a member select, covered below).
    rejects(
        "module top;
  typedef struct { int f; } s_t;
  function automatic void f(); s_t s; s <= '{f: 3}; endfunction
  initial begin f(); #1 $display(\"done\"); end
endmodule",
        NONBLOCKING,
    );
}

#[test]
fn member_of_automatic_aggregate_nba_accepted() {
    // The reference compiles and runs this: the write lands on the member and
    // matures in the NBA region, so an immediate blocking read still sees 0.
    let msgs = run(
        "member",
        r#"module top;
  typedef struct { int f; } s_t;
  int out;
  function automatic void f(); s_t s; s.f <= 1; out = s.f; endfunction
  initial begin f(); #1 $display("R| member out=%0d", out); $finish; end
endmodule"#,
    );
    assert!(msgs.iter().any(|m| m == "member out=0"));
}

#[test]
fn automatic_dynamic_and_queue_and_assoc_element_nba_accepted() {
    // Heap-backed collection elements commit via the context-NBA rename
    // (deferred value, not an immediate blocking write).
    let msgs = run(
        "colls",
        r#"module top;
  int rv; int rq0; int ra0;
  task automatic f();
    int da[]; int q[$]; int aa[int];
    da = new[2]; da[0] = 5; da[0] <= 7;
    q.push_back(1); q[0] <= 9;
    aa[0] <= 11;
    #1;
    rv = da[0]; rq0 = q[0]; ra0 = aa[0];
  endtask
  initial begin f(); #1 $display("R| q0=%0d da0=%0d aa0=%0d", rq0, rv, ra0); $finish; end
endmodule"#,
    );
    assert!(msgs.iter().any(|m| m == "q0=9 da0=7 aa0=11"));
}