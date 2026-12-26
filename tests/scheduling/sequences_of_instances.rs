//! IEEE 1800-2023 §9.4.2.4, §16.8, §16.13.6: a sequence can be waited on and
//! its `triggered` read wherever it is declared, with and without arguments.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// A sequence of the same instance, another instance, an interface, a
/// generate block, a generate array, a clocking block and a package.
#[test]
fn event_controls() {
    let got = lines(
        r#"
package sp; sequence ps(c, x); @(posedge c) x ##1 x; endsequence endpackage
interface sif(input logic clk, a); sequence is; @(posedge clk) a ##1 a; endsequence endinterface
module sub(input logic clk, a);
  sequence s; @(posedge clk) a ##1 a; endsequence
  int n = 0, m = 0;
  initial forever begin @(s); n++; end
  always @(s) m++;
endmodule
module top;
  logic clk = 0, a = 0; int n[7] = '{default: 0}; always #5 clk = !clk;
  sub u(clk, a); sif i0(clk, a);
  if (1) begin : g sequence gs; @(posedge clk) a ##1 a; endsequence end
  for (genvar i = 0; i < 2; i++) begin : ga sequence gs; @(posedge clk) (a && i) ##1 a; endsequence end
  clocking cb @(posedge clk); input a; sequence cs; a ##1 a; endsequence endclocking
  sequence inner(x); x ##1 x; endsequence
  sequence outer; @(posedge clk) inner(a); endsequence
  initial forever begin @(u.s); n[0]++; end
  initial forever begin @(i0.is); n[1]++; end
  initial forever begin @(g.gs); n[2]++; end
  initial forever begin @(ga[1].gs); n[3]++; end
  initial forever begin @(cb.cs); n[4]++; end
  initial forever begin @(sp::ps(clk, a)); n[5]++; end
  always @(outer) n[6]++;
  initial begin #12 a = 1; #26 a = 0; #10 $display("T|%0d %0d %p", u.n, u.m, n); $finish; end
endmodule
"#,
    );
    assert_eq!(got, ["2 2 '{2, 2, 2, 2, 2, 2, 2}"]);
}

/// `triggered` of an instance with arguments, in a procedure, an assertion
/// and an action block.
#[test]
fn triggered_with_arguments() {
    let got = lines(
        r#"
package sp; sequence ps(logic c, logic x); @(posedge c) x ##1 x; endsequence endpackage
module sub(input logic clk, a);
  sequence s(logic x, y = 1); @(posedge clk) x ##1 x && y; endsequence
  int n = 0, m = 0, k = 0;
  initial forever begin wait (s(a).triggered); n++; @(negedge clk); end
  c: cover property (@(posedge clk) 1) if (s(.x(a)).triggered) m++;
  d: cover property (@(posedge clk) s(a).triggered) k++;
endmodule
module top;
  logic clk = 0, a = 0; int np = 0; always #5 clk = !clk;
  sub u0(clk, a); sub u1(clk, a);
  initial forever begin wait (sp::ps(clk, a).triggered); np++; @(negedge clk); end
  initial begin #12 a = 1; #26 a = 0; #10 $display("T|%0d %0d %0d %0d %0d %0d %0d", u0.n, u1.n, np, u0.m, u1.m, u0.k, u1.k); $finish; end
endmodule
"#,
    );
    assert_eq!(got, ["2 2 2 2 2 2 2"]);
}

/// `u.s` as an operand of a property.
#[test]
fn sequences_of_instances_in_assertions() {
    let got = lines(
        r#"
module sub(input logic clk, a); sequence s; @(posedge clk) a ##1 a; endsequence endmodule
module top;
  logic clk = 0, a = 0; int n = 0, f = 0; always #5 clk = !clk;
  sub u(clk, a); sub v[1:0](clk, {a, 1'b0});
  c: cover property (@(posedge clk) u.s) n++;
  d: assert property (@(posedge clk) v[1].s |-> 0) else f++;
  e: assert property (@(posedge clk) v[0].s |-> 0) else f += 10;
  initial begin #12 a = 1; #26 a = 0; #10 $display("T|%0d %0d", n, f); $finish; end
endmodule
"#,
    );
    assert_eq!(got, ["2 2"]);
}

/// A subroutine call in a sequence runs for the assertion that evaluates the
/// sequence, and for the event control that waits on it, and not for the
/// declaration alone.
#[test]
fn actions_of_a_match_run_once() {
    let got = lines(
        r#"
module top;
  logic clk = 0, a = 0; int n[5] = '{default: 0}; always #5 clk = !clk;
  function void hit(int i); n[i]++; endfunction
  sequence s0; (a, hit(0)); endsequence
  property p0; @(posedge clk) a |-> s0; endproperty
  c0: assert property (p0);
  property p1; @(posedge clk) a |-> (a, hit(1)); endproperty
  c1: assert property (p1);
  sequence s2; @(posedge clk) (a, hit(2)); endsequence
  sequence s3; @(posedge clk) (a, hit(3)); endsequence
  initial forever @(s3);
  sequence s4; @(posedge clk) (a, hit(4)); endsequence
  task waits(); forever begin wait (s4.triggered); @(negedge clk); end endtask
  initial waits();
  initial begin #12 a = 1; #20 a = 0; #10 $display("T|%p", n); $finish; end
endmodule
"#,
    );
    assert_eq!(got, ["'{2, 2, 0, 2, 2}"]);
}
