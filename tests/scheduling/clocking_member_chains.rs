//! IEEE 1800-2023 §14.3, §14.5, §14.13, §14.16: a member or an element at any
//! depth below a clockvar is read from the sample, driven at the clocking
//! event and waited on, and a clockvar may be bound to such a member.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// Read, drive and wait, through the instance, a virtual interface and a
/// method.
#[test]
fn members_of_an_array_below_a_clockvar() {
    let got = lines(
        r#"
package p;
  typedef struct packed {logic [3:0] a; logic v;} m_t;
  typedef struct packed {m_t [1:0] n; logic r;} s_t;
endpackage
interface ifc(input logic clk); import p::*;
  s_t di, dout;
  clocking cb @(posedge clk); default input #1step output #0; input di; output dout; endclocking
endinterface
module top; import p::*;
  logic clk = 0; always #5 clk = !clk;
  ifc i0(clk); virtual ifc v = i0; int n = 0;
  class C; virtual ifc v; task t(); $display("T|%h", v.cb.di.n[1].a); v.cb.dout.n[1].a <= 4'h9; endtask endclass
  C c = new;
  initial begin #7 @(v.cb.di.n[1].a); n++; end
  initial begin
    c.v = i0; i0.di = '0; i0.dout = '0; #10 i0.di.n[1].a = 4'h6;
    @(v.cb); i0.di.n[1].a = 0; $display("T|%h %h", v.cb.di.n[1].a, i0.cb.di.n[1].a);
    v.cb.dout.n[1].v <= 1'b1; v.cb.dout.n[0].a[1:0] <= 2'b10; c.t();
    #1 $display("T|%b %b %h %0d", i0.dout.n[1].v, i0.dout.n[0].a[1:0], i0.dout.n[1].a, n); $finish;
  end
endmodule
"#,
    );
    assert_eq!(got, ["6 6", "6", "1 10 9 1",]);
}

/// A clockvar that names a member, an element or a select of one, in an
/// interface and in a module.
#[test]
fn clockvars_bound_to_members() {
    let got = lines(
        r#"
package p;
  typedef struct packed {logic [3:0] a; logic v;} m_t;
  typedef struct packed {m_t [1:0] n; logic [1:0][3:0] w; logic r;} s_t;
endpackage
interface ifc(input logic clk); import p::*;
  s_t s, arr[2]; initial begin s = '0; arr = '{default: 0}; end
  clocking cb @(posedge clk); default input #1step output #0;
    inout x = s.n[1].a; output y = s.w[0]; input z = arr[1].r; inout u = arr[1].n[0].a[2:1];
  endclocking
endinterface
module top;
  logic clk = 0; always #5 clk = !clk; ifc i0(clk); virtual ifc v = i0;
  p::s_t t = '0;
  clocking cm @(posedge clk); default input #1step output #0; inout x = t.n[0].a; endclocking
  initial begin
    #7 i0.s.n[1].a = 9; i0.arr[1].r = 1; i0.arr[1].n[0].a = 4'b0100; t.n[0].a = 5;
    @(posedge clk); i0.s.n[1].a = 0; i0.arr[1].r = 0; i0.arr[1].n[0].a = 0; t.n[0].a = 0;
    #1 $display("T|%h %b %b %h", v.cb.x, i0.cb.z, v.cb.u, cm.x);
    @(posedge clk); v.cb.x <= 4'ha; i0.cb.y <= 4'hb; v.cb.u <= 2'b11; cm.x <= 4'hc;
    #1 $display("T|%h %h %h %h", i0.s.n[1].a, i0.s.w[0], i0.arr[1].n[0].a, t.n[0].a);
    $display("T|%b", i0.s); $finish;
  end
endmodule
"#,
    );
    assert_eq!(got, ["9 1 10 5", "a b 6 c", "1010000000000010110",]);
}

/// A local handle of the name of a clocking block keeps its own members.
#[test]
fn a_variable_hides_the_clocking_block() {
    let got = lines(
        r#"
module top;
  typedef struct packed {logic [3:0] a; logic v;} m_t;
  class C; m_t di[2]; endclass
  logic clk = 0; m_t di[2];
  clocking cb @(posedge clk); input di; endclocking
  function automatic int f(); C cb = new; cb.di[1].a = 7; return cb.di[1].a; endfunction
  initial $display("T|%0d", f());
endmodule
"#,
    );
    assert_eq!(got, ["7"]);
}
