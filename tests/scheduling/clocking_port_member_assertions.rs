//! IEEE 1800-2017 §23.3.3, §16.5.1, §14.13: a concurrent assertion reads a
//! member of a packed structure that arrives through a port. In a design with
//! a clocking block it read the whole structure: the level of each block's
//! clock is looked up through the port connections, and the name found there
//! stayed on the connection that the assertion's `q.v` is built from.
//! Reference, Verilator 5.046: the expected lines, except for the named
//! sequence, which it does not support.

use super::clocking_lines as t_lines;

const PKG: &str = "`timescale 1ns/1ns
package p;
  typedef struct packed { logic [5:0] tag; logic v; logic last; } r_t;
  typedef struct packed { r_t r; logic [2:0] n; } o_t;
endpackage
interface cki(input logic clk);
  logic a;
  clocking cb @(posedge clk); input a; endclocking
endinterface
";

/// Every form of concurrent assertion, over a constant structure.
#[test]
fn each_kind_of_assertion_reads_the_member() {
    for body in [
        "assert property (@(posedge clk) !q.v) else $display(\"T|%b\", q.v);",
        "assert property (@(posedge clk) $bits(q.v) == 1) else $display(\"T|bits\");",
        "assert property (@(posedge clk) {q.v, q.last} == 2'b01) else $display(\"T|concat\");",
        "assert property (@(posedge clk) disable iff (q.v) !q.last) else n++;
         final if (n != 4) $display(\"T|disabled, %0d\", n);",
        "property low(x); @(posedge clk) !x; endproperty
         assert property (low(q.v)) else $display(\"T|argument\");",
        "sequence s; q.last && !q.v; endsequence
         assert property (@(posedge clk) s |-> !q.v) n++; else $display(\"T|sequence\");
         final if (n != 4) $display(\"T|sequence, %0d\", n);",
        "cover property (@(posedge clk) q.v) $display(\"T|cover\");",
        "assume property (@(posedge clk) q.v == 0) else $display(\"T|assume\");",
        "assert property (@(posedge clk) o.n == 3) else $display(\"T|vector\");",
        "assert property (@(posedge clk) !o.r.v) else $display(\"T|nested\");",
        "assert property (@(posedge clk) !e[1].v) else $display(\"T|element\");",
    ] {
        let src = format!(
            r#"{PKG}module chk(input logic clk, input p::r_t q, input p::o_t o, input p::r_t [1:0] e);
  int n = 0;
  {body}
endmodule
module top;
  logic clk = 0; always #5 clk = !clk;
  p::r_t q; assign q = '{{tag: 0, v: 0, last: 1}};
  p::o_t o; assign o = '{{r: q, n: 3}};
  p::r_t [1:0] e; assign e = {{q, q}};
  cki i(clk);
  chk c(.*);
  initial begin #42 $finish; end
  final $display("T|end");
endmodule
"#
        );
        assert_eq!(t_lines(&src), ["end"], "{src}");
    }
}

/// The port has another name than its actual and passes through two levels,
/// and the checker is bound. The members change at every clock.
#[test]
fn a_member_through_two_levels_and_a_bound_checker() {
    let src = format!(
        r#"{PKG}module chk(input logic clk, input p::r_t s, input logic [5:0] now);
  int n = 0;
  a_v: assert property (@(posedge clk) s.v == now[1]) n++; else $display("T|v %b", now);
  a_tag: assert property (@(posedge clk) s.tag == now) n++; else $display("T|tag %b", now);
  final $display("T|%0d", n);
endmodule
module leaf(input logic clk, input p::r_t w, input logic [5:0] k); endmodule
module mid(input logic clk, input p::r_t m, input logic [5:0] k);
  leaf l(.clk, .w(m), .k);
endmodule
bind leaf chk c(.clk, .s(w), .now(k));
module top;
  logic clk = 0; always #5 clk = !clk;
  logic [5:0] k = 0; always @(posedge clk) k <= k + 1;
  p::r_t q; assign q = '{{tag: k, v: k[1], last: 1}};
  cki i(clk);
  mid m(.clk, .m(q), .k);
  initial begin #92 $finish; end
endmodule
"#
    );
    assert_eq!(t_lines(&src), ["18"], "{src}");
}

/// The clocking block is in the module of the assertion, and is its clock.
#[test]
fn an_assertion_in_the_module_of_the_clocking_block() {
    let src = format!(
        r#"{PKG}module chk(input logic clk, input p::r_t q);
  default clocking cb @(posedge clk); input q; endclocking
  int n = 0;
  assert property (q.last && !q.v) n++; else $display("T|fail");
  final $display("T|%0d", n);
endmodule
module top;
  logic clk = 0; always #5 clk = !clk;
  p::r_t q; assign q = '{{tag: 0, v: 0, last: 1}};
  chk c(.clk, .q);
  initial begin #42 $finish; end
endmodule
"#
    );
    assert_eq!(t_lines(&src), ["4"], "{src}");
}

/// The assertion is in the interface that declares the clocking block.
#[test]
fn an_assertion_in_the_interface_of_the_clocking_block() {
    let src = format!(
        r#"{PKG}interface bus(input logic clk, input p::r_t q);
  clocking cb @(posedge clk); input q; endclocking
  int n = 0;
  assert property (@(posedge clk) q.last && !q.v) n++; else $display("T|fail");
  final $display("T|%0d", n);
endinterface
module top;
  logic clk = 0; always #5 clk = !clk;
  p::r_t q; assign q = '{{tag: 0, v: 0, last: 1}};
  bus b(.clk(clk), .q(q));
  initial begin #42 $finish; end
endmodule
"#
    );
    assert_eq!(t_lines(&src), ["4"], "{src}");
}
