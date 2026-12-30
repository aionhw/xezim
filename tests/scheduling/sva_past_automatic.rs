//! IEEE 1800-2023 §16.5.1: when a past value of an automatic variable
//! is referenced by a sampled value function, the current value of the
//! automatic variable is taken instead. `$past(av)` in a procedural
//! concurrent assertion read the default value (the captured slot has
//! no sample history), and `$past(b[i])` with an automatic index read
//! x/0 instead of the past value of `b` at the current index.

use xezim::simulate;

fn output(src: &str) -> Vec<String> {
    simulate(src, 1000)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

#[test]
fn past_of_automatic_variable_is_its_current_value() {
    let out = output(
        r#"
module t;
  logic clk = 0, go = 0;
  int np = 0, nf = 0;
  always #5 clk = ~clk;
  task automatic tt();
    int av = 1;
    a1: assert property (@(posedge clk) go |-> $past(av) == av) np++;
    else nf++;
    a2: assert property (@(posedge clk) go |-> $stable(av) && !$rose(av)) np++;
    else nf++;
  endtask
  initial begin
    @(negedge clk); go = 1; tt();
    @(negedge clk); go = 0; #30;
    $display("np=%0d nf=%0d", np, nf);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["np=2 nf=0"], "{out:?}");
}

#[test]
fn past_of_indexed_value_uses_current_automatic_index() {
    let out = output(
        r#"
module t;
  logic clk = 0;
  logic [3:0] b = 4'b1010, r = 4'bxxxx;
  always #5 clk = ~clk;
  task automatic tt();
    for (int i = 0; i < 4; i++) begin
      a1: assert property (@(posedge clk) $past(b[i])) r[i] = 1'b1;
      else r[i] = 1'b0;
    end
  endtask
  initial begin
    tt();
    repeat (2) @(posedge clk);
    #1 $display("r=%b", r);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["r=1010"], "{out:?}");
}
