//! IEEE 1800-2023 §8.29/§8.30 class-heap reclamation regression (audit item M1):
//! - M1a: `ObjectHeap` free-list handle recycling must not starve the GC trigger.
//!   A monotonic allocation counter (not the free-list-bounded `heap.len()`) must
//!   fire collection even when recycled handles leave the heap length stable.
//! - M1b: a `std::weak_reference#(T)` must clear once its referent is unreachable,
//!   including across an alloc-free `#1` advance after the strong handle is set to
//!   null (and without the old module-scope `prev_val`/static-AST-literal pins).
use std::process::Command;

fn run_xezim(source: &str, top: &str, envs: &[(&str, &str)], tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_m1_gc_{}_{}", std::process::id(), tag));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("design.sv");
    std::fs::write(&file, source).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", top]).arg(&file);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let result = cmd.output().expect("run xezim");
    let stdout = String::from_utf8_lossy(&result.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success(),
        "simulation failed:\n{stdout}\n{stderr}"
    );
    stdout
}

// M1a: recycled free-list handles previously left `heap.len()` unchanged, so
// `grown = heap.len() - class_gc_heap_len` stayed 0 and GC never fired after the
// first sweep. Expect the weak referent (2nd `h = new`) to be collected and
// cleared (`weak_cleared=1`).
#[test]
fn m1a_recycled_handles_must_not_starve_gc() {
    let src = r#"
class item;
  int payload[16];
endclass
module top;
  item h;
  std::weak_reference#(item) w;
  initial begin
    for (int i = 0; i < 25000; i++) h = new;
    h = null;
    #1;
    h = new; w = new(h); h = null;
    for (int i = 0; i < 24000; i++) begin
      item tmp = new;
      #1;
    end
    $display("WEAK_CLEARED=%0d (exp 1)", w.get() == null);
  end
endmodule
"#;
    let out = run_xezim(src, "top", &[("XEZIM_GROWTH_TRACE", "10000")], "m1a");
    assert!(
        out.contains("WEAK_CLEARED=1"),
        "expected weak referent collected, got:\n{out}"
    );
}

// M1b: an alloc-free `#1` after `p = null` must still let the GC sweep the
// now-unreachable referent and clear the weak reference (no `prev_val` /
// static-AST-literal `#1`/loop-bound pins).
#[test]
fn m1b_weak_reference_clears_on_alloc_free_advance() {
    let src = r#"
class obj; int x; endclass
module top;
  obj p;
  std::weak_reference#(obj) w1, w2;
  initial begin
    p = new; w1 = new(p); #1; p = null; #1;
    $display("AFTER_NULL_W1=%0d (exp 1)", w1.get() == null);
    p = new; w2 = new(p); #1; p = null; #1;
    $display("AFTER_SECOND_W1=%0d (exp 1)", w1.get() == null);
    $display("AFTER_SECOND_W2=%0d (exp 1)", w2.get() == null);
  end
endmodule
"#;
    let out = run_xezim(src, "top", &[("XEZIM_CLASS_GC", "stress")], "m1b");
    for (tag, exp) in [
        ("AFTER_NULL_W1=1", "after_null w1 clear"),
        ("AFTER_SECOND_W1=1", "after_second w1 clear"),
        ("AFTER_SECOND_W2=1", "after_second w2 clear"),
    ] {
        assert!(
            out.contains(tag),
            "expected {exp} ({tag}), got:\n{out}"
        );
    }
}