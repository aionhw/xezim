//! IEEE 1800-2023 §6.21: a procedural `static` variable initializer that calls
//! a function or `new` runs once before any `initial` or `always` procedure
//! starts executing, not inline when control reaches the declaration (#1760).

#[test]
fn procedural_static_call_and_new_initializers_run_before_processes() {
    let src = r#"module top;
  class box;
    int v;
    function new(int x);
      v = x;
    endfunction
  endclass

  int g = 0;
  function automatic int bump();
    g++;
    return g;
  endfunction

  int seen_from_other = -1;
  initial begin
    seen_from_other = g;
  end

  initial begin
    int g_before = g;
    static int s = bump();
    static box b = new(42);
    if (0) begin
      static int dead_branch = bump();
      $display("unreachable %0d", dead_branch);
    end
    $display("T|before=%0d after=%0d s=%0d bv=%0d other=%0d", g_before, g, s, b.v, seen_from_other);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|l| l.starts_with("T|"))
        .collect();
    // Both `s = bump()` and `dead_branch = bump()` run before any initial block,
    // so `g` is already 2 when either initial block begins, and neither runs again.
    assert_eq!(lines, ["T|before=2 after=2 s=1 bv=42 other=2"]);
}

#[test]
fn procedural_static_process_self_still_runs_inline() {
    let src = r#"module top;
  initial begin
    static process p = process::self();
    $display("T|nonnull=%0d", p != null);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|l| l.starts_with("T|"))
        .collect();
    assert_eq!(lines, ["T|nonnull=1"]);
}
