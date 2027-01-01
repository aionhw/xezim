//! Cross-check parser, elaborator and simulator bindings in one design.

fn check(src: &str, expected: &[&str]) {
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let messages: Vec<_> = sim.output.iter().map(|m| m.message.trim()).collect();
    assert_eq!(messages, expected);
}

/// IEEE 1800-2023 §6.19.
#[test]
fn enum_previous_constant() {
    check(
        r#"
module top;
  parameter P = 1;
  enum {a = P, b = a + 1} m;
  initial $display("a=%0d b=%0d", a, b);
endmodule
"#,
        &["a=1 b=2"],
    );
}

/// IEEE 1800-2023 §20.6.2.
#[test]
fn constant_type_widths() {
    check(
        r#"
module register #(parameter int WIDTH = 8) (
  input  logic clk,
  input  logic [WIDTH-1:0] d,
  output logic [WIDTH-1:0] q
);
  for (genvar i = 0; i < WIDTH; i++)
    always_ff @(posedge clk) q[i] <= d[i];
endmodule

module top;
  localparam int L = $bits(logic), B = $bits(bit), R = $bits(real), I = $bits(int);
  logic clk = 0, d = 1, q;
  register #(.WIDTH($bits(logic))) u (.clk, .d, .q);
  initial begin
    $display("logic %0d, bit %0d, real %0d, int %0d", L, B, R, I);
    #1 clk = 1;
    #1 $display("q = %b", q);
  end
endmodule
"#,
        &["logic 1, bit 1, real 64, int 32", "q = 1"],
    );
}

/// IEEE 1800-2023 §18.17.
#[test]
fn randsequence_implicit_entry() {
    check(
        r#"
module t;
  int n = 0;
  initial begin
    randsequence()
      T: A STOP;
      A: { n++; };
      STOP: { n += 100; };
    endsequence
    if (n >= 100) $display("PASS"); else $display("FAIL n=%0d", n);
    $finish;
  end
endmodule
"#,
        &["PASS"],
    );
}

/// IEEE 1800-2023 §19.5.7.
#[test]
fn typed_coverpoint_truncates() {
    check(
        r#"
module t;
  int x;
  covergroup cg;
    bit [7:0] d: coverpoint x { bins lo = {[0:255]}; }
  endgroup
  cg h = new();
  initial begin
    x = 456; h.sample();
    if (h.get_coverage() > 0.0) $display("PASS");
    else $display("FAIL cov=%f", h.get_coverage());
    $finish;
  end
endmodule
"#,
        &["PASS"],
    );
}

/// IEEE 1800-2023 §19.3.
#[test]
fn task_entry_and_return_sample() {
    check(
        r#"
module top;
  int x;
  task t1(); x = 2; #1; endtask
  covergroup cg @@(begin t1 or end t1);
    cp: coverpoint x { bins one = {1}; bins two = {2}; }
  endgroup
  cg g = new();
  initial begin
    x = 1; t1();
    #1 $display("block %0.0f",g.get_inst_coverage());
    $finish;
  end
endmodule
"#,
        &["block 100"],
    );
}

/// IEEE 1800-2023 §19.3.
#[test]
fn task_return_only() {
    check(
        r#"
module top;
  int x = 1;
  task t(); #1 x=2; endtask
  covergroup cg @@(end t);
    cp: coverpoint x { bins done = {2}; }
  endgroup
  cg g = new;
  initial begin
    t(); #1;
    $display("end %0.0f",g.get_inst_coverage());
    $finish;
  end
endmodule
"#,
        &["end 100"],
    );
}

/// IEEE 1800-2023 §16.8.1.
#[test]
fn named_inherited_sequence_types() {
    check(
        r#"
module top;
 bit clk; int passes, failures;
 sequence s(bit a, b); a || b; endsequence
 a1: assert property (@(posedge clk) s(.a(2'b10),.b(2'b10))) passes++; else failures++;
 initial begin #1 clk=1; #1 $display("seq %0d %0d",passes,failures); $finish; end
endmodule
"#,
        &["seq 0 1"],
    );
}

/// IEEE 1800-2023 §16.14.6.1.
#[test]
fn const_cast_loop_index() {
    check(
        r#"
module t;
  logic clk = 0;
  bit foo[10];
  int pf = 0, ff = 0;
  always #5 clk = !clk;
  always @(posedge clk) begin
    for (int i = 0; i < 3; i++)
      a1: assert property (foo[const'(i)] == 1'b0) pf++; else ff++;
  end
  initial begin
    repeat (2) @(posedge clk);
    #1 $display("pf=%0d ff=%0d", pf, ff);
    $finish;
  end
endmodule
"#,
        &["pf=6 ff=0"],
    );
}

/// IEEE 1800-2023 §23.2.2.2.
#[test]
fn explicit_ansi_port_directions() {
    check(
        r#"
module m(output .P1(r[3:0]), .P2(r[7:4]), input .Q(s), ref .Y(x));
  logic [7:0] r = 8'hA5;
  logic s;
  logic x;
  initial x = 1;
endmodule
module top;
  logic [3:0] w, v;
  logic q = 1;
  logic y;
  m u(.P1(w), .P2(v), .Q(q), .Y(y));
  initial begin
    #1;
    $display("W|%h|%h|%b|%b", w, v, y, u.s);
    $finish;
  end
endmodule
"#,
        &["W|5|a|1|1"],
    );
}

/// IEEE 1800-2023 §19.6.1.4.
#[test]
fn cross_function_queue() {
    check(
        r#"
module t;
  int a = 0, b = 0;
  covergroup cg;
    ca: coverpoint a { bins v[] = {[0:1]}; }
    cb: coverpoint b { bins v[] = {[0:1]}; }
    X: cross ca, cb {
      function CrossQueueType f(int lim);
        for (int i = 0; i < lim; i++) f.push_back('{i, i});
      endfunction
      bins one = f(2);
    }
  endgroup
  cg cg_inst;
  initial begin
    cg_inst = new;
    a = 1; b = 1; cg_inst.sample();
    $display("cov=%0.2f", cg_inst.get_coverage());
    $finish;
  end
endmodule
"#,
        &["cov=44.44"],
    );
}

/// IEEE 1800-2023 §19.6.1.2.
#[test]
fn cross_with_match_count() {
    check(
        r#"
module top;
  int a,b;
  covergroup cg;
    ca: coverpoint a { bins lo = {[0:1]}; bins hi = {2}; }
    cb: coverpoint b { bins lo = {0}; }
    X: cross ca,cb { bins one = X with (ca >= 0) matches 2; }
  endgroup
  cg g = new();
  initial begin
    a=1;b=0;g.sample();
    $display("matches %0.2f",g.get_inst_coverage());
    $finish;
  end
endmodule
"#,
        &["matches 66.67"],
    );
}

/// IEEE 1800-2023 §6.19. A const variable is not a parameter.
#[test]
fn const_variable_in_enum() {
    let err = xezim::simulate("module top; const int C=1; enum {a=C+1} m; endmodule", 10)
        .err()
        .expect("expected nonconstant enum initializer");
    assert!(err.contains("const variable"), "{err}");
}

/// IEEE 1800-2023 §16.8.1. A read-only input retains its declared width.
#[test]
fn typed_sequence_signal() {
    check(
        r#"
module t;
  logic [1:0] v=2'b10; logic clk = 0;
  int pc = 0, fc = 0;
  sequence s(bit x); x; endsequence
  a1: assert property (@(posedge clk) s(v)) pc++; else fc++;
  initial begin
    #5 clk = 1;
    #6;
    $display("pc=%0d fc=%0d", pc, fc);
    $finish;
  end
endmodule
"#,
        &["pc=0 fc=1"],
    );
}
