//! §16.14.6.2/§16.14.6.4: disabling a procedural concurrent assertion
//! or the outermost scope of its procedure clears the pending
//! (not yet matured) instances from the procedural assertion queue.
//! Other assertions' pending instances remain, a matured instance is
//! not impacted by any disable, and disabling a task or a
//! non-outermost scope flushes nothing.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100_000).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

fn assert_line(lines: &[String], want: &str) {
    assert!(
        lines.iter().any(|l| l == want),
        "expected `{want}`, got {lines:?}"
    );
}

/// §16.14.6.4: `disable a1` in the same time step as the queueing
/// clears a1's pending instance; execution continues after it.
#[test]
fn disable_assertion_label_clears_pending_instance() {
    let l = lines(
        r#"
module t; logic clk=0, a=1, b=0; int pf=0, ff=0, after=0;
  default clocking @(posedge clk); endclocking
  always #5 clk=!clk;
  always @(a) begin
    a1: assert property (a ##2 b) pf++; else ff++;
    disable a1;
    after++;
  end
  initial begin
    #1 a=0; #1 a=1; repeat(5) @(posedge clk); #1;
    $display("label pf=%0d ff=%0d after=%0d", pf, ff, after);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "label pf=0 ff=0 after=2");
}

/// §16.14.6.4: only the named assertion's pending instances are
/// cleared; a sibling assertion queued in the same execution still
/// matures, and an instance queued without the disable still runs.
#[test]
fn disable_label_leaves_sibling_and_later_instances() {
    let l = lines(
        r#"
module t;
  logic clk=0; always #5 clk=!clk;
  logic bad=0, ok=0, other=0; int fc1=0, fc2=0;
  default clocking @(posedge clk); endclocking
  always @(bad or ok) begin
    a1: assert property (bad) else fc1++;
    a2: assert property (other) else fc2++;
    if (ok) disable a1;
  end
  initial begin
    #12 ok=1; #10 $display("sibling fc1=%0d fc2=%0d", fc1, fc2);
    ok=0; #10 $display("later fc1=%0d fc2=%0d", fc1, fc2);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "sibling fc1=0 fc2=1");
    assert_line(&l, "later fc1=1 fc2=2");
}

/// §16.14.6.4: once an instance has matured (the Observed region of
/// the queueing time step), no disable impacts it — neither the
/// assertion label nor the outermost scope, in a later time step.
#[test]
fn matured_instance_survives_later_disable() {
    let l = lines(
        r#"
module t; logic clk=0, a=0, b=0, c=0; int ff=0, gf=0;
  default clocking @(posedge clk); endclocking
  always #5 clk=!clk;
  always @(a) begin : b1 a1: assert property (b) else ff++; end
  always @(c) begin : b2 a2: assert property (b) else gf++; end
  initial begin
    #1 a=1; c=1;
    #1 disable b1.a1; disable b2;
    repeat(4) @(posedge clk); #1;
    $display("matured ff=%0d gf=%0d", ff, gf);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "matured ff=1 gf=1");
}

/// §16.14.6.2/§16.14.6.4: disabling the outermost scope in the same
/// time step as the queueing flushes the whole queue — from inside
/// the procedure itself, and from another procedure.
#[test]
fn disable_outermost_scope_flushes_queue() {
    let l = lines(
        r#"
module t; logic clk=0, a=0, b=0, clr=0, d=0; int ff=0, gf=0;
  always #5 clk=!clk;
  initial begin : proc
    @(negedge clk); a=1;
    a1: assert property (@(posedge clk) a ##2 b) else ff++;
    disable proc;
  end
  always @(d) begin : b2
    a2: assert property (@(posedge clk) b) else gf++;
    a3: assert property (@(posedge clk) b) else gf++;
  end
  always @(posedge clr) disable b2;
  initial begin
    #1 d=1; #0 clr=1;
    repeat(8) @(posedge clk); #1;
    $display("outermost ff=%0d gf=%0d", ff, gf);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "outermost ff=0 gf=0");
}

/// §16.14.6.4: disabling a non-outermost scope does not flush the
/// pending queue.
#[test]
fn disable_inner_scope_does_not_flush() {
    let l = lines(
        r#"
module t; logic clk=0, a=0, b=0; int ff=0;
  default clocking @(posedge clk); endclocking
  always #5 clk=!clk;
  always @(a) begin : b1
    begin : inner
      a1: assert property (b) else ff++;
    end
    disable inner;
  end
  initial begin
    #1 a=1; repeat(4) @(posedge clk); #1;
    $display("inner ff=%0d", ff);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "inner ff=1");
}
