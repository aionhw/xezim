//! §19.3 / §19.8.1: a covergroup with both constructor formals and
//! `with function sample` formals sees both. The sample formals used to be
//! bound in a frame that the constructor formals' frame then hid, so no bin
//! was ever hit. Every expected number was cross-checked against the
//! reference simulator.

use xezim::simulate;

#[test]
fn constructor_and_sample_formals_together() {
    let sim = simulate(
        r#"
module tb;
  int x;
  covergroup s_cg with function sample (int v);
    cp : coverpoint v { bins b0 = {0}; bins b9 = {9}; }
  endgroup
  covergroup c_cg (int lo, int hi);
    cp : coverpoint x { bins in_lo = {[lo:lo+1]}; bins in_hi = {[hi-1:hi]}; }
  endgroup
  covergroup sc_cg (int lo, int hi) with function sample (int v);
    cp : coverpoint v { bins in_lo = {[lo:lo+1]}; bins in_hi = {[hi-1:hi]}; }
  endgroup
  covergroup sc2_cg (int lo, int hi) with function sample (int v);
    cp : coverpoint v { bins in_lo = {[lo:lo]}; bins in_hi = {[hi:hi]}; }
  endgroup
  covergroup sc3_cg (int lo) with function sample (int v);
    cp : coverpoint v { bins b = {lo}; bins z = {5}; }
  endgroup
  s_cg s = new();
  c_cg c = new(0, 9);
  sc_cg sc = new(0, 9);
  sc2_cg sc2 = new(0, 9);
  sc3_cg sc3 = new(0);
  initial begin
    s.sample(0);
    x = 0; c.sample();
    sc.sample(0);
    sc2.sample(0);
    sc3.sample(0);
    $display("s=%0.2f c=%0.2f sc=%0.2f sc2=%0.2f sc3=%0.2f", s.get_inst_coverage(), c.get_inst_coverage(), sc.get_inst_coverage(), sc2.get_inst_coverage(), sc3.get_inst_coverage());
  end
endmodule
"#,
        100_000,
    )
    .expect("simulate failed");
    let l: Vec<String> = sim
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect();
    assert!(
        l.iter()
            .any(|m| m == "s=50.00 c=50.00 sc=50.00 sc2=50.00 sc3=50.00"),
        "{l:?}"
    );
}

/// §19.8.1 and §13.5.3–§13.5.4: gaps and named arguments bind to formal slots.
#[test]
fn named_and_omitted_sample_arguments() {
    check_sample(
        r#"
module tb;
  covergroup cg(bit [11:0] expected)
      with function sample(int a = 1, int b = 2, int c = 3);
    option.per_instance = 1;
    cp: coverpoint {a[3:0], b[3:0], c[3:0]} { bins hit = {expected}; }
  endgroup
  cg g;
  initial begin
    for (int i = 0; i < 8; i++) begin
      case (i)
        0: begin g = new(12'h426); g.sample(.c(6), .a(4)); end
        1: begin g = new(12'h426); g.sample(4, .c(6)); end
        2: begin g = new(12'h153); g.sample(, 5, ); end
        3: begin g = new(12'h126); g.sample(, , 6); end
        4: begin g = new(12'h426); g.sample(.a(4), .b(), .c(6)); end
        5: begin g = new(12'h123); g.sample(); end
        6: begin g = new(12'h423); g.sample(4); end
        7: begin g = new(12'h423); g.sample(4,); end
      endcase
      if (g.get_inst_coverage() != 100.0)
        $fatal(1, "sample argument case %0d", i);
    end
    $display("PASS");
    $finish;
  end
endmodule
"#,
    );
}

/// §19.8.1: embedded and hierarchical covergroups support named and omitted sample arguments.
#[test]
fn embedded_and_hierarchical_named_sample_arguments() {
    check_sample(
        r#"
class C #(int W = 4);
  covergroup cg with function sample(int a = 7, int b = 0);
    option.per_instance = 1;
    cp_a: coverpoint a { bins hit = {W}; }
    cp_b: coverpoint b { bins hit = {6}; }
  endgroup
  function new();
    cg = new();
  endfunction
  function void sample_inside();
    int b = 6;
    cg.sample(.b(b), .a(W));
  endfunction
endclass

module child #(parameter int K = 8);
  covergroup cg with function sample(int a = 8, int b = 0);
    option.per_instance = 1;
    cp: coverpoint {a[3:0], b[3:0]} { bins hit = {8'h85}; }
  endgroup
  cg g = new();
endmodule

module tb;
  child u0();
  initial begin
    automatic C#(7) obj = new;
    automatic C#(9) other = new;
    obj.cg.sample(.b(6));
    other.sample_inside();
    u0.g.sample(.b(5));
    if (obj.cg.get_inst_coverage() != 100.0 || other.cg.get_inst_coverage() != 100.0)
      $fatal(1, "class-embedded sample arguments");
    if (u0.g.get_inst_coverage() != 100.0)
      $fatal(1, "hierarchical sample arguments");
    $display("PASS");
    $finish;
  end
endmodule
"#,
    );
}

/// §19.8.1 and §13.5.4: binding retains the sample formal's type and ref actuals.
#[test]
fn named_sample_arguments_keep_formal_types() {
    check_sample(
        r#"
package pkg;
  parameter int P = 42;
  typedef enum bit [1:0] { IDLE, ACTIVE } state_t;
  typedef struct packed { bit [3:0] hi; bit [3:0] lo; } payload_t;
  function automatic int add_one(int v);
    return v + 1;
  endfunction
endpackage

module tb;
  int x = 17;
  int y = 23;

  covergroup cg with function sample(
      ref int r, const ref int cr, input int a,
      input real d = 1.5, input logic signed [7:0] sv = -3,
      input string s = "hello", input int p = pkg::P,
      input pkg::state_t state = pkg::ACTIVE,
      input pkg::payload_t data = pkg::payload_t'(8'h96),
      input int f = pkg::add_one(2));
    cp_r: coverpoint r { bins first = {17}; bins second = {19}; }
    cp_cr: coverpoint cr { bins first = {23}; bins second = {29}; }
    cp_a: coverpoint a { bins hit = {4}; }
    cp_d: coverpoint (d == 1.5) { bins hit = {1}; }
    cp_sv: coverpoint (sv < 0 && sv == -3) { bins hit = {1}; }
    cp_s: coverpoint 1 iff (s == "hello") { bins hit = {1}; }
    cp_p: coverpoint p { bins hit = {42}; }
    cp_state: coverpoint state { bins hit = {pkg::ACTIVE}; }
    cp_data: coverpoint data { bins hit = {8'h96}; }
    cp_f: coverpoint f { bins hit = {3}; }
  endgroup
  cg g = new;
  initial begin
    g.sample(.a(4), .r(x), .cr(y));
    if (g.cp_r.get_inst_coverage() != 50.0 || g.cp_cr.get_inst_coverage() != 50.0)
      $fatal(1, "first ref and const ref actuals");
    x = 19;
    y = 29;
    g.sample(.cr(y), .a(4), .r(x), .d(), .s());
    if (g.get_inst_coverage() != 100.0)
      $fatal(1, "sample argument types and current ref values");
    $display("PASS");
    $finish;
  end
endmodule
"#,
    );
}

/// §13.5.3: only the selected argument expression runs, even when sampling is stopped.
#[test]
fn sample_argument_side_effects_and_stop() {
    check_sample(
        r#"
package counters;
  int defaults = 0;
  function automatic int default_value();
    defaults++;
    return 5;
  endfunction
endpackage

module tb;
  int actuals = 0;
  function automatic int actual_value();
    actuals++;
    return 4;
  endfunction
  covergroup cg with function sample(int a, int b = counters::default_value());
    cp: coverpoint {a[3:0], b[3:0]} { bins explicit_value = {8'h46}; bins omitted = {8'h45}; }
  endgroup
  covergroup plain;
    cp: coverpoint actuals { bins hit = {3}; }
  endgroup
  cg g = new;
  plain plain_group = new;
  initial begin
    g.stop();
    g.sample(.a(actual_value()));
    if (actuals != 1 || counters::defaults != 1 || g.get_inst_coverage() != 0.0)
      $fatal(1, "stopped sample must evaluate arguments without recording hits");
    g.start();
    g.sample(.b(6), .a(actual_value()));
    if (actuals != 2 || counters::defaults != 1 || g.get_inst_coverage() != 50.0)
      $fatal(1, "supplied actual must run once and suppress the default");
    g.sample(actual_value(), );
    if (actuals != 3 || counters::defaults != 2 || g.get_inst_coverage() != 100.0)
      $fatal(1, "omitted default must run once");
    plain_group.sample();
    if (plain_group.get_inst_coverage() != 100.0)
      $fatal(1, "plain sample()");
    $display("PASS");
    $finish;
  end
endmodule
"#,
    );
}

/// §19.8.1: a compiled edge block uses the same named and omitted argument binding.
#[test]
fn sample_in_always_posedge() {
    check_sample(
        r#"
`timescale 1ns/1ps
module tb;
  bit clk = 0;
  bit second = 0;
  covergroup cg with function sample(int a = 1, int b = 2);
    cp: coverpoint {a[3:0], b[3:0]} { bins named = {8'h15}; bins gap = {8'h42}; }
  endgroup
  cg g = new;

  always @(posedge clk) begin
    if (second)
      g.sample(4, );
    else
      g.sample(.b(5));
  end

  initial begin
    #1 clk = 1;
    #1;
    if (g.get_inst_coverage() != 50.0)
      $fatal(1, "first edge sample");
    $display("FIRST");
    clk = 0;
    second = 1;
    #1 clk = 1;
    #1;
    if (g.get_inst_coverage() != 100.0)
      $fatal(1, "second edge sample");
    $display("PASS");
    $finish;
  end
endmodule
"#,
    );
}

fn check_sample(source: &str) {
    let sim = simulate(source, 100_000).expect("simulate failed");
    let lines: Vec<_> = sim.output.iter().map(|o| o.message.trim()).collect();
    assert!(lines.contains(&"PASS"), "{lines:?}");
}
