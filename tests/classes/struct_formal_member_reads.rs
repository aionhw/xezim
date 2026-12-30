//! IEEE 1800-2023 §7.2, §8.25, §13.5.1, §13.5.2: a class method that reads
//! members of an unpacked-struct input formal compiles, whether the formal is
//! declared as the struct or as a type parameter bound to it, and gives the
//! interpreter's values. A member written in the callee stays in the callee
//! (pass by value).
//!
//! The binder stores such a formal member by member in the activation frame
//! (`x.kind`, `x.v`, nested `o.in1.a`). The compiled body reads each member
//! it names from a register seeded from that frame entry, so the member
//! reads, writes and real-property arithmetic all see one copy.
//!
//! Expected values (`struct_formal_member_reads.sv`), with i = 0..299,
//! kind "I" when i % 5 == 0, else "G" for odd i and "SS" for even i,
//! v = i/4, n = i - 100, u = i, b = i mod 256 (x when i % 50 == 7),
//! nib = i mod 16, big = i << 33. `write` skips kind "I", leaving the 240
//! values J = {i : i % 5 != 0}, whose sum is 44850 - 8850 = 36000:
//!   * sum = 36000 / 4 = 9000.0; cnt = 36000 - 240 * 100 = 12000;
//!     neg = |J ∩ [0, 99]| = 80; big_u = |J ∩ [201, 299]| = 80;
//!     xs = |{7, 57, 107, 157, 207, 257}| = 6 (a 4-state member keeps x);
//!     bsum = sum over the other 234 of (i mod 256) + (i mod 16) = 27968;
//!     bigsum = 36000 << 33; kinds = 120 * (1 + 10) + 120 * 2 = 1560.
//!   * the type-parameter sink sees all 300: acc = sum of i/4 * (i - 100)
//!     = 1117512.5; hits = 150 odd - 30 odd multiples of 5 = 120.
//!   * scratch = sum of 2(i - 100) + round(i/4 + 1) + len(kind) +
//!     ((i + 1) mod 16) = 43908 (§6.12.2 rounds ties away from zero; the
//!     string write keeps each kind's length).
//!   * fallback_write = sum of i/2 + (i - 100) = 37275.0.
//!   * nest = sum of i + round(1.5 i) + byte'(i) + len(tag) = 113518, with
//!     byte'(i) signed (i - 256 for i in 128..255) and tag "abc" when
//!     i % 3 == 0, else "z".
//!   * two = sum of i/4 + 1.5 i + i - (i - 100) = 108487.5.
//!   * arr (an unpacked array member, still declined) = sum of 3i + 1 =
//!     134850; fwd (written, then passed whole, still declined) = 300 * 99;
//!     pk (a packed struct formal) = sum of i mod 256 = 33586.
//!
//! The reference simulator gives every value above except `xs` and `bsum`:
//! it models `logic` with two states, so the six x samples read as 0 there
//! (xs = 0, bsum + 56). Those two are derived by hand from §6.11 and
//! §13.5.1: an input struct formal copies the actual's 4-state member.

use std::path::Path;
use std::process::Command;

fn run(envs: &[(&str, &std::ffi::OsStr)]) -> String {
    let test_file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/classes/struct_formal_member_reads.sv");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let output = cmd
        .arg("--simulate")
        .arg("-s")
        .arg("top")
        .arg(test_file.to_str().unwrap())
        .output()
        .expect("Failed to execute xezim");
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The member-reading methods compile and run compiled (every call's frame
/// entries fit the leaf registers), the declined shapes still decline, and
/// every value matches.
#[test]
fn struct_formal_member_readers_compile() {
    let out = run(&[("XEZIM_FALLBACK_SITES", "1".as_ref())]);
    for m in [
        "sb.write",
        "tsb.write",
        "sb.scratch",
        "sb.fallback_write",
        "sb.nest",
        "sb.two",
    ] {
        assert!(
            out.contains(&format!("runs-compiled scope={m}\n")),
            "{m} did not run compiled:\n{out}"
        );
        assert!(
            !out.lines()
                .any(|l| l.starts_with("[FALLBACK] plan-decline")
                    && l.ends_with(&format!("scope={m}"))),
            "{m} declined:\n{out}"
        );
    }
    assert!(!out.contains("leaf-seed-mismatch"), "{out}");
    // Accumulators and leaf updates must retain fractional values on the VM.
    for m in ["sb.write", "tsb.write", "sb.fallback_write"] {
        assert!(
            !out.lines()
                .any(|l| l.starts_with("[FALLBACK] stmt") && l.contains(&format!("scope={m} "))),
            "{out}"
        );
    }
    for m in ["sb.arr", "sb.fwd_after_write"] {
        assert!(
            out.contains(&format!(
                "plan-decline reason=formal_struct_use scope={m}\n"
            )),
            "{m} did not decline:\n{out}"
        );
    }
    assert!(!out.contains("TAG_FAIL"), "{out}");
    assert!(out.contains("TAG_PASS"), "no TAG_PASS:\n{out}");
}

/// Compiled from the first call: no interpreted warm-up hides a compiled
/// value.
#[test]
fn struct_formal_member_readers_compiled_first_call() {
    let out = run(&[("XEZIM_METHOD_TIER", "0".as_ref())]);
    assert!(!out.contains("TAG_FAIL"), "{out}");
    assert!(out.contains("TAG_PASS"), "no TAG_PASS:\n{out}");
}

/// The interpreter gives the same values.
#[test]
fn struct_formal_member_readers_interpreted() {
    let out = run(&[("XEZIM_COMPILE_METHODS", "0".as_ref())]);
    assert!(!out.contains("TAG_FAIL"), "{out}");
    assert!(out.contains("TAG_PASS"), "no TAG_PASS:\n{out}");
}

/// A cold run stores the compiled blocks; a warm run reuses them with the
/// leaf layout of the plan it builds afresh.
#[test]
fn cached_struct_formal_member_readers() {
    let cache = std::env::temp_dir().join(format!(
        "xezim-struct-leaf-cache-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    for run_kind in ["cold", "warm"] {
        let out = run(&[
            ("XEZIM_METHOD_TIER", "0".as_ref()),
            ("XEZIM_METHOD_CACHE", cache.as_os_str()),
        ]);
        assert!(!out.contains("TAG_FAIL"), "{run_kind}: {out}");
        assert!(out.contains("TAG_PASS"), "{run_kind}: no TAG_PASS:\n{out}");
    }
    let entries = std::fs::read_dir(&cache).map(|d| d.count()).unwrap_or(0);
    let _ = std::fs::remove_dir_all(&cache);
    assert!(entries > 0, "the cold run stored no compiled method");
}

#[test]
fn nested_struct_calls_preserve_fields_after_warmup() {
    let src = r#"
// IEEE 1800-2023 §§7.2, 13.5.1. Crossing the compilation threshold
// must not change how a struct is copied into the next activation.
module top;
  typedef struct { int a; int b; } pair_t;
  function automatic pair_t make_pair(int n);
    pair_t tmp;
    tmp.a = n; tmp.b = n + 1;
    return tmp;
  endfunction
  function automatic int read_pair(pair_t p);
    return p.a * 100 + p.b;
  endfunction
  function automatic int nested(int n);
    return read_pair(make_pair(n));
  endfunction
  class reader;
    function pair_t build(int n);
      pair_t tmp;
      tmp.a = n; tmp.b = n + 1;
      return tmp;
    endfunction
    function int get(pair_t p);
      return p.a * 100 + p.b;
    endfunction
    function int consume(int n);
      return get(build(n));
    endfunction
    static function int from_local(int n);
      pair_t v;
      v = make_pair(n);
      return read_pair(.p(v));
    endfunction
  endclass
  class generic_reader #(type T = pair_t);
    function int get(T p); return p.a * 100 + p.b; endfunction
    function int consume(int n); return get(make_pair(n)); endfunction
  endclass
  class caller;
    generic_reader#(pair_t) target = new;
    function int consume(int n); return target.get(make_pair(n)); endfunction
  endclass
  caller outer = new;
  generic_reader#(pair_t) g = new;
  reader r = new;
  initial begin
    int a, b, c, d, e;
    for (int i = 1; i <= 48; i++) begin
      a = nested(i);
      b = r.consume(i);
      c = reader::from_local(i);
      d = g.consume(i);
      e = outer.consume(i);
      if (a !== 101*i+1 || b !== a || c !== a || d !== a || e !== a)
        $display("FAIL %0d %0d %0d %0d %0d %0d", i, a, b, c, d, e);
    end
    $display("last %0d %0d %0d", a,b,c);
    $finish;
  end
endmodule
"#;
    assert_eq!(super::sim_output::run_messages(src), ["last 4849 4849 4849"]);
}
