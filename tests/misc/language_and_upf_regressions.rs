//! SystemVerilog and UPF regressions for reported elaboration and runtime failures.

use std::fs;
use std::process::Command;

fn verify(name: &str, sv: &str, upf: Option<&str>, expected: &[&str]) {
    let dir = std::env::temp_dir().join(format!("xezim-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("case.sv"), sv).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.current_dir(&dir).arg("--no-cache");
    if let Some(upf) = upf {
        fs::write(dir.join("case.upf"), upf).unwrap();
        cmd.args(["-s", "tb", "--upf", "case.upf", "--max-time", "100ns"]);
    }
    let output = cmd.arg("case.sv").output().unwrap();
    fs::remove_dir_all(&dir).unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert!(!text.contains("FAIL") && !text.contains("spins"), "{text}");
    for &line in expected {
        assert!(text.contains(line), "missing {line:?}\n{text}");
    }
}

#[test]
fn extern_method_uses_class_type_parameter() {
    // #2038
    verify(
        "extern_method_uses_class_type_parameter",
        r#"
class item; int v = 7; endclass
class holder #(type T = item);
  extern function void show(ref T x);
endclass
function void holder::show(ref T x);
  $display("x.v=%0d (expect 7)", x.v);
endfunction
module tb;
  initial begin
    holder#(item) h = new; item i = new;
    h.show(i);
  end
endmodule
"#,
        None,
        &["x.v=7"],
    );
}

#[test]
fn wide_power_expression_constrains_fixed_array_element() {
    // #2040
    verify(
        "wide_power_expression_constrains_fixed_array_element",
        r#"
module m5;
  typedef bit [63:0] uint64;
  localparam int unsigned W = 64;
  localparam int WS = 64;
  class c2d; rand uint64 cv[1][1]; endclass
  class a1 extends c2d; constraint k { cv[0][0] == (2**64-1); } endclass
  class a2 extends c2d; constraint k { cv[0][0] == (2**WS-1); } endclass
  class a3 extends c2d; constraint k { cv[0][0] == 2**W; } endclass
  class a4 extends c2d; constraint k { cv[0][0] == (2**40-1); } endclass
  class a5 extends c2d; constraint k { cv[0][0] == (2**W-1); } endclass
  class b5; rand uint64 cv[1]; constraint k { cv[0] == (2**W-1); } endclass
  class b6; rand uint64 cv;    constraint k { cv == (2**W-1); } endclass
  initial begin
    a1 x1 = new; a2 x2 = new; a3 x3 = new; a4 x4 = new; a5 x5 = new; b5 y5 = new; b6 y6 = new; uint64 p;
    $display("2-D == (2**64-1):  %0d %h", x1.randomize(), x1.cv[0][0]);
    $display("2-D == (2**WS-1):  %0d %h", x2.randomize(), x2.cv[0][0]);
    $display("2-D == 2**W:       %0d %h", x3.randomize(), x3.cv[0][0]);
    $display("2-D == (2**40-1):  %0d %h", x4.randomize(), x4.cv[0][0]);
    $display("2-D == (2**W-1):   %0d %h", x5.randomize(), x5.cv[0][0]);
    $display("1-D == (2**W-1):   %0d %h", y5.randomize(), y5.cv[0]);
    $display("scalar == (2**W-1):%0d %h", y6.randomize(), y6.cv);
    p = (2**W-1); $display("procedural uint64 p = (2**W-1): %h", p);
    p = (2**40-1); $display("procedural uint64 p = (2**40-1): %h", p);
  end
endmodule
"#,
        None,
        &[
            "2-D == (2**64-1):  1 ffffffffffffffff",
            "2-D == (2**40-1):  1 000000ffffffffff",
        ],
    );
}

#[test]
fn clockvar_struct_member_waits_for_a_change() {
    // #2042
    verify(
        "clockvar_struct_member_waits_for_a_change",
        r#"
typedef struct packed { logic alert_p; logic alert_n; } tx_t;
interface aif(input logic clk);
  tx_t tx;
  logic [1:0] v;
  clocking mcb @(posedge clk);
    input tx;
    input v;
  endclocking
endinterface
class mon;
  virtual aif vif;
  int n[5];
  task w(int k);
    repeat (6) begin
      case (k)
        0: @(vif.mcb.tx.alert_p);   // struct member of clockvar via vif
        1: @(vif.tx.alert_p);       // struct member, plain signal via vif
        2: @(vif.mcb.tx);           // whole clockvar via vif
        3: @(vif.mcb.v[1]);         // bit of vector clockvar via vif
      endcase
      n[k]++;
      if (n[k] > 3 && $time == 0) begin $display("k=%0d spins at time 0", k); return; end
    end
  endtask
endclass
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  aif u(clk);
  mon m;
  int nm;
  initial forever begin @(u.mcb.tx.alert_p); nm++; if (nm > 3 && $time == 0) begin $display("module @(u.mcb.tx.alert_p) spins"); break; end end
  initial begin
    u.tx = 2'b01; u.v = 2'b01;
    m = new; m.vif = u;
    for (int k = 0; k < 4; k++) fork automatic int kk = k; m.w(kk); join_none
    #32 begin u.tx = 2'b10; u.v = 2'b10; end
    #40 begin u.tx = 2'b01; u.v = 2'b01; end
    #40 begin u.tx = 2'b10; u.v = 2'b10; end
    #40;
    $display("counts after 152ns: vif.mcb.tx.alert_p=%0d vif.tx.alert_p=%0d vif.mcb.tx=%0d vif.mcb.v[1]=%0d module u.mcb.tx.alert_p=%0d (expect 3 each, 4 for clockvar initial x->value)",
             m.n[0], m.n[1], m.n[2], m.n[3], nm);
    $finish;
  end
endmodule
"#,
        None,
        &[
            "vif.mcb.tx.alert_p=4 vif.tx.alert_p=3 vif.mcb.tx=4 vif.mcb.v[1]=4 module u.mcb.tx.alert_p=4",
        ],
    );
}

#[test]
fn combinational_logic_reads_nested_generate_scope() {
    // #2044
    verify(
        "combinational_logic_reads_nested_generate_scope",
        r#"
module top;
  logic src = 0;
  logic top_star, top_comb;
  always @* top_star = outer[0].inner[0].temp;
  always_comb top_comb = outer[0].inner[0].temp;
  for (genvar i = 0; i < 1; i++) begin : outer
    for (genvar j = 0; j < 2; j++) begin : inner
      wire temp = src && (j == 0);
      if (j == 1) begin : rd
        wire via_outer = outer[0].inner[0].temp;
        wire via_inner = inner[0].temp;
        logic via_star, via_comb;
        always @* via_star = outer[0].inner[0].temp;
        always_comb via_comb = outer[0].inner[0].temp;
        initial begin
          #1 $display("before=%b%b%b%b", via_outer, via_inner, via_star, via_comb);
          src = 1;
          #1 $display("after=%b%b%b%b", via_outer, via_inner, via_star, via_comb);
          $display("top=%b%b", top_star, top_comb);
          $finish;
        end
      end
    end
  end
endmodule
"#,
        None,
        &["before=0000", "after=1111", "top=11"],
    );
}

#[test]
fn compiled_select_sign_extends_index() {
    // #2046
    verify(
        "compiled_select_sign_extends_index",
        r#"
module top;
  reg [3:-4] din = 8'b0000_1000;      // din[-1] = 1
  reg signed [4:0] n = 0;             // signed 5-bit index
  integer          k = 0;             // integer index
  reg a; wire b = din[n]; wire c = din[k];
  always @(*) a = din[n];
  initial begin
    #1 n = -1; k = -1;
    #1 $display("always=%b assign=%b assign_int=%b initial=%b (expect 1 1 1 1)", a, b, c, din[n]);
  end
endmodule
module top2;
  reg [3:-4] din = 8'b0001_1000;      // din[0] = 1, din[-1] = 1
  reg signed [4:0] n = 0;
  wire [1:0] b = din[n +: 2];
  initial begin
    #1 n = -1;
    #1 $display("+: assign=%b initial=%b (expect 11 11)", b, din[n +: 2]);
  end
endmodule
module run; top a(); top2 b(); endmodule
"#,
        None,
        &[
            "always=1 assign=1 assign_int=1 initial=1",
            "+: assign=11 initial=11",
        ],
    );
}

#[test]
fn compiled_conditional_uses_common_arm_width() {
    // #2048
    verify(
        "compiled_conditional_uses_common_arm_width",
        r#"
module top;
  reg a = 1;
  reg signed [1:0] b = 2'sb11;
  reg signed [2:0] c = 3'sb000;
  wire y_assign = ^(a ? b : c);
  wire [2:0] sel = a ? b : c;
  initial #1 $display("assign=%b sel=%b initial=%b (expect 1 111 1)", y_assign, sel, ^(a ? b : c));
endmodule
"#,
        None,
        &["assign=1 sel=111 initial=1"],
    );
}

#[test]
fn named_result_resolves_string_type_parameter() {
    // #2050
    verify(
        "named_result_resolves_string_type_parameter",
        r#"
class P #(type T = string);
  function T named(); named = "hello"; endfunction
  function T grown(); grown = "hel"; grown = {grown, "lo!"}; endfunction
  function T explicit(); return "hello"; endfunction
endclass
module tb;
  initial begin
    automatic P #(string) p = new();
    $display("'%s' '%s' '%s'", p.named(), p.grown(), p.explicit());
  end
endmodule
"#,
        None,
        &["'hello' 'hello!' 'hello'"],
    );
}

#[test]
fn upf_corruption_uses_type_defaults() {
    // #2051
    verify(
        "upf_corruption_uses_type_defaults",
        r#"
module dut;
  real              rv;
  string            sv;
  typedef struct { logic [3:0] a; logic b; } s_t;
  s_t               s;
  logic [3:0]       packed_v;
endmodule
module tb;
  import UPF::*;
  dut u_dut();
  initial begin
    u_dut.rv = 3.14;
    u_dut.sv = "hi";
    u_dut.s.a = 4'hA; u_dut.s.b = 1'b1;
    u_dut.packed_v = 4'h5;
    #1 supply_on("/tb/VDD", 1.0); supply_on("/tb/VSS", 0.0);
    #1 supply_off("/tb/VDD");
    #1 begin
      if (u_dut.rv == 0.0 && u_dut.sv == "" &&
          u_dut.s.a === 4'bx && u_dut.s.b === 1'bx &&
          u_dut.packed_v === 4'bx)
        $display("PASS: non-integral and unpacked-struct values corrupted");
      else
        $error("FAIL: rv=%f sv=[%s] s.a=%h s.b=%b packed=%h",
               u_dut.rv, u_dut.sv, u_dut.s.a, u_dut.s.b, u_dut.packed_v);
    end
    #1 $finish;
  end
endmodule
"#,
        Some(
            r#"
upf_version 2.1
set_design_top tb
create_supply_net VDD
create_supply_net VSS
create_supply_port VDD
create_supply_port VSS
connect_supply_net VDD -ports {VDD}
connect_supply_net VSS -ports {VSS}
create_power_domain PD -elements {u_dut}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
"#,
        ),
        &["PASS: non-integral and unpacked-struct values corrupted"],
    );
}

#[test]
fn upf_isolation_selects_inputs() {
    // #2059 and core#446: the clamp belongs to the isolated receiver.
    verify(
        "upf_isolation_selects_inputs",
        r#"
module dut(input logic a, output logic y);
  assign y = a;
endmodule
module tb;
  import UPF::*;
  logic a = 1, iso = 0, y;
  dut u_dut(.a(a), .y(y));
  initial begin
    supply_on("/tb/VDD", 1.0); supply_on("/tb/VSS", 0.0);
    #1 iso = 1;
    #1 if (a === 1'b1 && u_dut.a === 1'b0 && y === 1'b0)
         $display("PASS: input clamped");
       else $error("FAIL: driver=%b receiver=%b output=%b", a, u_dut.a, y);
    #1 $finish;
  end
endmodule
"#,
        Some(
            r#"
upf_version 2.1
set_design_top tb
create_supply_net VDD
create_supply_net VSS
create_supply_port VDD
create_supply_port VSS
connect_supply_net VDD -ports {VDD}
connect_supply_net VSS -ports {VSS}
create_power_domain PD -elements {u_dut}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
set_isolation iso0 -domain PD -applies_to inputs -clamp_value 0 -isolation_signal iso -isolation_sense high
"#,
        ),
        &["PASS: input clamped"],
    );
}

#[test]
fn non_ansi_typedef_port_preserves_range() {
    // #2061
    verify(
        "non_ansi_typedef_port_preserves_range",
        r#"
package types;
  typedef logic [0:7] vec;
  typedef vec alias_t;
endpackage
module child(d, v, a, b, c, l, r, s);
  input types::alias_t d;
  output types::alias_t v;
  output int a, b, l, r;
  output logic [4:0] c, s;
  always_comb v = d;
  assign a = $left(d), b = $right(d), c = d[1:5];
  assign l = $left(v), r = $right(v), s = v[1:5];
endmodule
module top;
  logic [7:0] d = 8'hb3;
  wire [7:0] v;
  wire signed [31:0] a, b, l, r;
  wire [4:0] c, s;
  child u(d, v, a, b, c, l, r, s);
  initial #1 $display("PORT_GEOMETRY %0d %0d %h %0d %0d %h", a, b, c, l, r, s);
endmodule
"#,
        None,
        &["PORT_GEOMETRY 0 7 0c 0 7 0c"],
    );
}

#[test]
fn upf_retention_respects_exclusions() {
    // #2062
    verify(
        "upf_retention_respects_exclusions",
        r#"
module dut;
  logic r, n;
endmodule
module tb;
  import UPF::*;
  dut u_dut();
  initial begin
    supply_on("/tb/VDD",1.0); supply_on("/tb/VSS",0.0);
    #1 u_dut.r=1; u_dut.n=1;
    #1 supply_off("/tb/VDD");
    #1 $display("r=%b n=%b (expect r=1 n=x)", u_dut.r, u_dut.n);
    #1 $finish;
  end
endmodule
"#,
        Some(
            r#"
upf_version 2.1
set_design_top tb
create_supply_net VDD
create_supply_net VSS
create_supply_port VDD
create_supply_port VSS
connect_supply_net VDD -ports {VDD}
connect_supply_net VSS -ports {VSS}
create_power_domain PD -elements {u_dut}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
set_retention RET -domain PD -elements {u_dut} -exclude_elements {u_dut/n}
"#,
        ),
        &["r=1 n=x"],
    );
}

#[test]
fn upf_isolation_update_adds_elements() {
    // #2063
    verify(
        "upf_isolation_update_adds_elements",
        r#"
module dut(output logic a, output logic b);
  assign a = 1'b1; assign b = 1'b1;
endmodule
module tb;
  import UPF::*;
  logic iso = 1;
  wire a, b;
  dut u_dut(.a(a), .b(b));
  initial begin
    supply_on("/tb/VDD", 1.0); supply_on("/tb/VSS", 0.0);
    #1 $display("t=1 iso=%b a=%b b=%b (expect a=0 b=0)", iso, a, b);
    #1 $finish;
  end
endmodule
"#,
        Some(
            r#"
upf_version 2.1
set_design_top tb
create_supply_net VDD
create_supply_net VSS
create_supply_port VDD
create_supply_port VSS
connect_supply_net VDD -ports {VDD}
connect_supply_net VSS -ports {VSS}
create_power_domain PD -elements {u_dut}
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
set_isolation ISO0 -domain PD -elements {u_dut/a} -clamp_value 0 -isolation_signal iso -isolation_sense high
set_isolation ISO0 -domain PD -update -elements {u_dut/b}
"#,
        ),
        &["t=1 iso=1 a=0 b=0"],
    );
}

#[test]
fn wide_inside_tolerance_compares_high_bits() {
    // xezim-core#412
    verify(
        "wide_inside_tolerance_compares_high_bits",
        r#"
module top;
  logic [255:0] c, v;
  initial begin
    c = (256'd1 << 180) + 10;
    v = (256'd1 << 180) + 12;
    $display("in=%b out=%b", v inside {[c +/- 2]}, v inside {[c +/- 1]});
  end
endmodule
"#,
        None,
        &["in=1 out=0"],
    );
}

#[test]
fn inherited_cast_size_hides_wildcard_types() {
    // xezim-core#413
    verify(
        "inherited_cast_size_hides_wildcard_types",
        r#"
package a; typedef logic [2:0] W; endpackage
package b; typedef logic [3:0] W; endpackage
module top;
  import a::*; import b::*;
  class Base; localparam int W = 8; endclass
  class Middle extends Base; endclass
  class Child extends Middle;
    function int narrow(int value); return W'(value); endfunction
  endclass
  initial begin
    Child c = new;
    $display("narrow=%0d", c.narrow(300));
  end
endmodule
"#,
        None,
        &["narrow=44"],
    );
}

#[test]
fn extern_method_sees_package_wildcard_import() {
    // xezim-core#418
    verify(
        "extern_method_sees_package_wildcard_import",
        r#"
package bp; parameter int BUS_DW = 32; endpackage
package cp;
  import bp::*;
  parameter int LOCALW = 32;
  localparam int LP = 32;
  class C;
    extern function void f();
  endclass
  function void C::f();
    bit [BUS_DW-1:0] a = '1;      // imported pkg param
    bit [LOCALW-1:0] b = '1;      // same-pkg parameter
    bit [LP-1:0]     c = '1;      // same-pkg localparam
    bit [bp::BUS_DW-1:0] d = '1;  // scoped name
    logic [BUS_DW-1:0] e = '1;
    $display("a=%0d b=%0d c=%0d d=%0d e=%0d (expect 32 each)", $bits(a), $bits(b), $bits(c), $bits(d), $bits(e));
  endfunction
endpackage
module t;
  import cp::*;
  initial begin C c = new; c.f(); end
endmodule
"#,
        None,
        &["a=32 b=32 c=32 d=32 e=32"],
    );
}

#[test]
fn child_generate_condition_reads_package_constant() {
    // xezim-core#420
    verify(
        "child_generate_condition_reads_package_constant",
        r#"
package p;
  parameter logic [2:0] HIGH = 3'b011;
endpackage
module c ();   // does not import p
  for (genvar i = 0; i < 3; i++) begin : g
    if (p::HIGH[i]) begin : a_p initial $display("%m if/else    -> high (i=%0d)", i); end
    else            begin : a_n initial $display("%m if/else    -> low  (i=%0d)", i); end
    if (p::HIGH[i]) begin : d_p initial $display("%m if only    -> high (i=%0d)", i); end
  end
  if (p::HIGH[1]) begin : k_p initial $display("%m const index -> high"); end
  else            begin : k_n initial $display("%m const index -> low"); end
  initial $display("%m p::HIGH=%b at run time", p::HIGH);
endmodule
module top;
  c u_c();
  for (genvar i = 0; i < 3; i++) begin : g
    if (p::HIGH[i]) begin : a_p initial $display("%m top        -> high (i=%0d)", i); end
    else            begin : a_n initial $display("%m top        -> low  (i=%0d)", i); end
  end
endmodule
"#,
        None,
        &[
            "top.u_c.g[0].a_p",
            "top.u_c.g[1].d_p",
            "top.u_c.g[2].a_n",
            "top.u_c.k_p",
        ],
    );
}

#[test]
fn child_generate_localparam_reads_package_constant() {
    // xezim-core#420
    verify(
        "child_generate_localparam_reads_package_constant",
        r#"
package p;
  localparam int unsigned OP_BITS = 4;
endpackage
module wrap;
  if (1) begin : g
    localparam int W = p::OP_BITS;
    initial #1 $display("in generate-if:  W=%0d (expect 4)", W);
  end
  for (genvar i = 0; i < 1; i++) begin : f
    localparam int W = p::OP_BITS;
    initial #1 $display("in generate-for: W=%0d (expect 4)", W);
  end
  begin : b
    localparam int W = p::OP_BITS;
    initial #1 $display("in plain block:  W=%0d (expect 4)", W);
  end
  localparam int W0 = p::OP_BITS;
  initial #1 $display("module level:    W=%0d (expect 4)", W0);
endmodule
module top;
  wrap a();
endmodule
"#,
        None,
        &[
            "in generate-if:  W=4",
            "in generate-for: W=4",
            "in plain block:  W=4",
            "module level:    W=4",
        ],
    );
}

#[test]
fn udp_unconnected_ordered_input_is_high_impedance() {
    // xezim-core#422
    verify(
        "udp_unconnected_ordered_input_is_high_impedance",
        r#"
primitive lat (q, d, g, n, p, gnd);
  output q; input d, g, n, p, gnd; reg q;
  table
     *  0  ?  1  0   : ? : - ;
     0  1  ?  1  0   : ? : 0 ;
     1  1  ?  1  0   : ? : 1 ;
     0  1  ?  1 (?0) : ? : 0 ;
     1  1  ?  1 (?0) : ? : 1 ;
  endtable
endprimitive
module top;
  reg d, g, p, gnd, n;
  wire q1, q2;
  lat u1 (q1, d, g, n, p, gnd);   // notifier driven 0
  lat u2 (q2, d, g,  , p, gnd);   // notifier left unconnected (z)
  initial begin
    n = 0; d = 0; g = 1; p = 1; gnd = 1;
    #10 gnd = 0;
    #1 $display("q1=%b q2=%b (expect 0 0)", q1, q2);
    $finish;
  end
endmodule
"#,
        None,
        &["q1=0 q2=0"],
    );
}

#[test]
fn constant_function_restores_shadowed_locals() {
    // xezim-core#424
    verify(
        "constant_function_restores_shadowed_locals",
        r#"
module r;
  function integer f(input integer x);
    begin
      begin : blk
        integer x;      // shadows the input
        x = 7;
      end
      f = x + 1;        // must use the INPUT x, not blk.x
    end
  endfunction
  localparam P = f(1);
  initial $display("P=%0d runtime=%0d (expect 2 2)", P, f(1));
endmodule
"#,
        None,
        &["P=2 runtime=2"],
    );
}

#[test]
fn concatenated_module_output_contributes_each_net_driver() {
    // xezim-core#426
    verify(
        "concatenated_module_output_contributes_each_net_driver",
        r#"
module drv(output [3:0] O); assign O = 4'b0110; endmodule
module top;
  wire [1:0] P, Q;
  wor  [1:0] X;
  wand [1:0] Y;
  wor  [3:0] W;
  drv d1(.O({P, Q}));      // P <- 01, Q <- 10
  assign P = 2'bzz;        // second driver, high-z: P should stay 01
  drv d2(.O({X, Y}));      // X <- 01, Y <- 10
  assign X = 2'b10;        // X = 01 | 10 = 11
  assign Y = 2'b11;        // Y = 10 & 11 = 10
  drv d3(.O(W));           // whole-net connection
  assign W = 4'b1000;      // W = 0110 | 1000 = 1110
  initial #1 $display("P=%b X=%b Y=%b W=%b (expect 01 11 10 1110)", P, X, Y, W);
endmodule
"#,
        None,
        &["P=01 X=11 Y=10 W=1110"],
    );
}

#[test]
fn randsequence_production_passes_return_value() {
    // xezim-core#429
    verify(
        "randsequence_production_passes_return_value",
        r#"
module t;
  int r = 0, sum = 0;
  initial begin
    randsequence(m)
      m : p { r = p; };
      int p : { return 5; };
    endsequence
    randsequence(m)
      m : p(3) p(7) { sum = p[1] + p[2]; };
      bit [2:0] p(int x) : { if (x == 3) return x * 3; return x; }
                          { $fatal(1, "executed after return"); };
    endsequence
    $display("r=%0d sum=%0d", r, sum);
    $finish;
  end
endmodule
"#,
        None,
        &["r=5 sum=8"],
    );
}
