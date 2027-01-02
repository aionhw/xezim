//! §16.14.6.1: a procedural concurrent assertion saves its const
//! expressions and automatic variables when the attempt is queued, in
//! contrast to static variables, which are sampled in the Preponed
//! region. The §16.14.6.1 example: `i` is static (§6.21), so after the
//! first clock cycle every queued execution checks `foo[10]`, the sampled
//! final value from the previous execution; in the first cycle the
//! sampled value is its default, 0. A `const'(i)` read keeps the
//! per-iteration value instead.

fn lines(src: &str, prefix: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100).expect("simulate");
    sim.output
        .iter()
        .map(|l| l.message.clone())
        .filter(|l| l.starts_with(prefix))
        .collect()
}

/// Implicit static `i`: first cycle sampled 0 (ten failures, `foo[0]` is
/// 0), second cycle sampled 10 (ten passes).
#[test]
fn static_block_local_is_sampled_not_captured() {
    let src = r#"
module t; logic clk = 0; bit foo[11]; int pf = 0, ff = 0;
  always #5 clk = !clk;
  always @(posedge clk) begin int i;
    for (i = 0; i < 10; i++) a1: assert property (foo[i]) pf++; else ff++;
  end
  initial begin
    foo[10] = 1;
    repeat (2) @(posedge clk);
    #1 $display("PSL pf=%0d ff=%0d", pf, ff);
    $finish;
  end
endmodule
"#;
    assert_eq!(lines(src, "PSL"), ["PSL pf=10 ff=10"]);
}

/// Explicit static with an initializer: the first cycle samples the
/// initializer, the second the final value. The `const'(i)` form and an
/// automatic loop variable keep their per-iteration values.
#[test]
fn static_init_const_cast_and_automatic_forms() {
    let src = r#"
module t; logic clk = 0; bit foo[11]; bit bar[11];
  int p1 = 0, f1 = 0, p2 = 0, f2 = 0, p3 = 0, f3 = 0, p4 = 0, f4 = 0;
  always #5 clk = !clk;
  always @(posedge clk) begin static int i = 5;
    for (i = 0; i < 10; i++) a1: assert property (foo[i]) p1++; else f1++;
  end
  always @(posedge clk) begin int j;
    for (j = 0; j < 10; j++)
      a2: assert property (foo[const'(j)] == 0 && foo[j]) p2++; else f2++;
  end
  always @(posedge clk) begin
    for (int k = 0; k < 10; k++) a3: assert property (bar[k] == 0) p3++; else f3++;
  end
  always @(posedge clk) begin static int m = 10;
    for (m = 0; m < 10; m++) a4: assert property (bar[m]) p4++; else f4++;
  end
  initial begin
    foo[5] = 1; foo[10] = 1; bar[10] = 1;
    repeat (2) @(posedge clk);
    #1 $display("PSL2 %0d/%0d %0d/%0d %0d/%0d %0d/%0d",
          p1, f1, p2, f2, p3, f3, p4, f4);
    $finish;
  end
endmodule
"#;
    // a1: sampled 5 then 10, both set. a2: sampled j is 0 then 10, so the
    // first cycle fails; in the second, const'(j) is per iteration and
    // only j == 5 fails, where foo[5] is set. a3: automatic per
    // iteration, all clear. a4: sampled 10 both cycles.
    assert_eq!(lines(src, "PSL2"), ["PSL2 20/0 9/11 20/0 20/0"]);
}
