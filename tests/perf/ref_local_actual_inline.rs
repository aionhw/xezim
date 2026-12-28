//! §13.5.2, §13.4: calls whose `ref` actual is itself a `ref` formal, an
//! `inout` formal or a block local, and a call to a function with no
//! arguments that writes a module variable, inline into a compiled timed
//! process instead of sending it to the interpreter.
//!
//! An inlined `ref` formal lives in a register that is written back on
//! return. That is only equivalent to an alias while nothing else can see
//! the actual during the call: the callee chain must name nothing but its
//! own formals and locals, and no second writable actual may reach the same
//! variable. Calls that break either rule (two `ref` formals bound to one
//! variable; a callee that reads the variable its `ref` chain is bound to)
//! stay on the interpreter, and their aliasing stays visible.
//!
//! The expected lines are the interpreter's, from the same design run with
//! no process compilation; the first few are also checked by hand.
use std::process::Command;

fn run(src: &str) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_ref_local_inline_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "top",
            path.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_PROC_FSM", "1")
        .env("XEZIM_PROC_LOOP_STATS", "1")
        .env("XEZIM_FALLBACK_SITES", "1")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

fn result_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("T|")).collect()
}

const INLINED: &str = r#"`timescale 1ns/1ns
module top;
  int unsigned g_st;
  int m, calls;

  function automatic int step(ref int unsigned s);
    s = s * 32'd1664525 + 32'd1013904223;
    return int'(s[7:0]);
  endfunction
  // A ref formal passed on as a ref actual; the read between the calls
  // sees the first call's write.
  function automatic int mid(ref int unsigned s);
    int a, b;
    int unsigned seen;
    a = step(s);
    seen = s;
    b = step(s);
    return a + b + int'(seen[3:0]);
  endfunction
  function automatic int top3(ref int unsigned s);
    return mid(s) + step(s);
  endfunction
  function automatic int io_outer(inout int unsigned s);
    int r;
    r = step(s);
    r += step(s);
    return r;
  endfunction
  function automatic int via_local(input int unsigned seed);
    int unsigned t;
    t = seed;
    void'(step(t));
    return int'(t % 1000);
  endfunction
  function automatic int bump_m();
    m = m + 3;
    calls++;
    return m * 2;
  endfunction

  initial begin
    int unsigned loc;
    int r;
    g_st = 1; m = 1; calls = 0;
    repeat (3) begin
      #1;
      r = top3(g_st);
      $display("T|top3 r=%0d g_st=%0d", r, g_st);
      r = io_outer(g_st);
      $display("T|io r=%0d g_st=%0d", r, g_st);
      loc = g_st % 97;
      r = mid(loc);
      $display("T|loc r=%0d loc=%0d", r, loc);
      r = loc + step(loc);
      $display("T|plain r=%0d loc=%0d", r, loc);
      r = via_local(g_st);
      $display("T|via_local r=%0d", r);
      r = m + bump_m() + m;
      $display("T|bump r=%0d m=%0d calls=%0d", r, m, calls);
    end
  end
endmodule
"#;

/// Every call in the process inlines: the process compiles with only its
/// `$display` statements left to the interpreter, and no function body runs
/// as a delegated free function.
#[test]
fn nested_ref_local_and_module_writing_calls_inline() {
    let text = run(INLINED);
    assert!(
        text.lines().any(|l| l.starts_with("[PROC-FSM] registered")),
        "the process was not compiled:\n{text}"
    );
    let stray: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("[FALLBACK]") && !l.contains("reason=Expr_display"))
        .collect();
    assert!(stray.is_empty(), "unexpected fallbacks:\n{text}");
    assert_eq!(
        result_lines(&text),
        [
            "T|top3 r=465 g_st=2165703038",
            "T|io r=293 g_st=217083232",
            "T|loc r=407 loc=1547203303",
            "T|plain r=1547203329 loc=2711868186",
            "T|via_local r=247",
            "T|bump r=13 m=4 calls=1",
            "T|top3 r=425 g_st=2388811721",
            "T|io r=375 g_st=2745540835",
            "T|loc r=313 loc=1527802221",
            "T|plain r=1527802453 loc=2984950760",
            "T|via_local r=462",
            "T|bump r=25 m=7 calls=2",
            "T|top3 r=257 g_st=2536995080",
            "T|io r=321 g_st=1009643386",
            "T|loc r=236 loc=1917371926",
            "T|plain r=1917372051 loc=1630783101",
            "T|via_local r=329",
            "T|bump r=37 m=10 calls=3",
        ],
        "{text}"
    );
}

const ALIASED: &str = r#"`timescale 1ns/1ns
module top;
  int unsigned g_st;
  int unsigned arr [0:3];
  typedef struct { int unsigned a; int unsigned b; } pair_t;
  pair_t pr;

  function automatic int step(ref int unsigned s);
    s = s * 32'd1664525 + 32'd1013904223;
    return int'(s[7:0]);
  endfunction
  function automatic int mid(ref int unsigned s);
    int a;
    a = step(s);
    return a + step(s);
  endfunction
  // Two ref formals bound to one variable alias each other.
  function automatic int two(ref int unsigned a, ref int unsigned b);
    a = 5;
    return int'(b);
  endfunction
  function automatic int pass_two(ref int unsigned x);
    return two(x, x);
  endfunction
  // The innermost callee reads the variable its ref chain is bound to.
  function automatic int sees_global(ref int unsigned s);
    s = 77;
    return int'(g_st);
  endfunction
  function automatic int chain_global(ref int unsigned s);
    return sees_global(s);
  endfunction

  initial begin
    int unsigned loc;
    int r;
    repeat (2) begin
      #1;
      loc = 1;
      r = two(loc, loc);
      $display("T|two r=%0d loc=%0d", r, loc);
      loc = 2;
      r = pass_two(loc);
      $display("T|pass_two r=%0d loc=%0d", r, loc);
      g_st = 3;
      r = chain_global(g_st);
      $display("T|global r=%0d g_st=%0d", r, g_st);
      arr[2] = 4;
      r = mid(arr[2]);
      $display("T|elem r=%0d arr2=%0d", r, arr[2]);
      pr.b = 6;
      r = mid(pr.b);
      $display("T|member r=%0d pr.b=%0d", r, pr.b);
    end
  end
endmodule
"#;

/// Shapes whose alias is observable keep the interpreter's aliasing: `a = 5`
/// is read back through `b`, and the callee reading the variable it was
/// handed by reference sees its own write. An array element and a struct
/// member passed down a `ref` chain update in place.
#[test]
fn observable_ref_aliases_keep_their_semantics() {
    let text = run(ALIASED);
    assert_eq!(
        result_lines(&text),
        [
            "T|two r=5 loc=5",
            "T|pass_two r=5 loc=5",
            "T|global r=77 g_st=77",
            "T|elem r=361 arr2=2754714582",
            "T|member r=213 pr.b=3533853992",
            "T|two r=5 loc=5",
            "T|pass_two r=5 loc=5",
            "T|global r=77 g_st=77",
            "T|elem r=361 arr2=2754714582",
            "T|member r=213 pr.b=3533853992",
        ],
        "{text}"
    );
}
