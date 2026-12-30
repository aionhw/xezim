use xezim::simulate;

/// IEEE 1800-2023 §11.4.2 (#3078).
#[test]
fn constant_increment_retains_sign() {
    let result = simulate(r#"
module sub;
  function automatic int down(int n); int s = 0; for (int i = n; i >= 0; i--) s = s * 3 + i; return s; endfunction
  function automatic int minus(int n); int s = 0; for (int i = n; i >= 0; i -= 1) s = s * 3 + i; return s; endfunction
  function automatic int wrap(int n); logic [2:0] c; c = n; c--; return c; endfunction
  localparam int A = down(3), B = minus(3), C = wrap(0);
  initial $display("i-- %0d, i -= 1 %0d, 3-bit 0-- %0d; at run time %0d %0d %0d", A, B, C, down(3), minus(3), wrap(0));
endmodule
module top; sub u (); endmodule
"#, 2000).expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(
        lines,
        ["i-- 102, i -= 1 102, 3-bit 0-- 7; at run time 102 102 7"]
    );
}

/// IEEE 1800-2023 §7.4.1 (#3075).
#[test]
fn compiled_stores_use_declared_ranges() {
    let result = simulate(
        r#"
module top;
  logic [6:1] v;
  logic [6:1][7:0] p;
  function automatic void sv(int x); v[x] = 1'b1; endfunction
  function automatic void sp(int x); p[x] = 8'he5; endfunction
  initial
    for (int i = 1; i <= 40; i++) begin
      v = '0; p = '0;
      sv(3); sp(3);
      if (i == 1 || i == 40) $display("call %0d: %b %h", i, v, p);
    end
endmodule
"#,
        2000,
    )
    .expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(
        lines,
        [
            "call 1: 000100 000000e50000",
            "call 40: 000100 000000e50000"
        ]
    );
}

/// IEEE 1800-2023 §10.9.1 (#737).
#[test]
fn keyed_array_function_actual() {
    let result = simulate(
        r#"
module top;
  function automatic int f(int a[2]); return a[0]; endfunction
  localparam int P = f('{0: 7, default: 0});
  localparam int Q = f('{0: 7, 1: 0});
  logic [P-1:0] w; logic [Q-1:0] x;
  initial $display("%0d %0d widths %0d %0d", P, Q, $bits(w), $bits(x));
endmodule
"#,
        2000,
    )
    .expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(lines, ["7 7 widths 7 7"]);
}

/// IEEE 1800-2023 §13.5.2 (#3077).
#[test]
fn packed_array_member_through_ref() {
    let result = simulate(
        r#"
typedef struct packed { logic [1:0][3:0] n; } o_t;
module top;
  int j = 0;
  o_t v = 8'h00, w = 8'h00;
  function automatic void f(ref o_t r);
    r.n[j] = 4'h5;
    r.n[1] = r.n[0];
  endfunction
  initial begin
    f(v);
    w.n[j] = 4'h5;
    w.n[1] = w.n[0];
    $display("through ref %h, direct %h", v, w);
  end
endmodule
"#,
        2000,
    )
    .expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(lines, ["through ref 55, direct 55"]);
}

/// IEEE 1800-2023 §11.4.12 (#3076).
#[test]
fn replication_has_self_determined_width() {
    let result = simulate(
        r#"
module top;
  logic d = 1;
  logic [7:0] r, c, u = 8'd1, k = 8'hff;
  logic e;
  wire [7:0] net = {1{'1}};
  always_comb r = {1{d ? '1 : '0}};
  always_comb c = k & bit'(d ? '1 : '0);
  always_comb e = u == {1{'1}};
  initial #1 $display("assign %h, always_comb %h, comparison %b, cast %h", net, r, e, c);
endmodule
"#,
        2000,
    )
    .expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(lines, ["assign 01, always_comb 01, comparison 1, cast 01"]);
}

/// IEEE 1800-2023 §26.3 (#3072).
#[test]
fn scoped_packed_constant() {
    let result = simulate(
        r#"
package p; localparam logic [1:0][3:0] V = 8'h75; endpackage
module top;
  int i = 1;
  logic [3:0] net;
  assign net = p::V[i];
  initial begin
    #1;
    $display("assign %h", net);
    $display("initial %h", p::V[1]);
    if (p::V[1] == 7) $display("if yes"); else $display("if no");
  end
endmodule
"#,
        2000,
    )
    .expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(lines, ["assign 7", "initial 7", "if yes"]);
}

/// IEEE 1800-2023 §7.4.1 (#3060).
#[test]
fn typedef_packed_struct_labels() {
    let result = simulate(
        r#"
module top;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } r_t;
  typedef r_t [0:2] up_t;
  typedef r_t [4:2] high_t;
  up_t u = 24'habcdef;
  high_t h = 24'habcdef;
  r_t [0:2] pu = 24'habcdef;     // the same types without a typedef
  r_t [4:2] ph = 24'habcdef;
  initial begin
    $display("read  %h %h  plain %h %h", u[0], h[4], pu[0], ph[4]);
    u[0] = 8'h12; h[4] = 8'h12; pu[0] = 8'h12; ph[4] = 8'h12;
    $display("write %h %h  plain %h %h", u, h, pu, ph);
  end
endmodule
"#,
        2000,
    )
    .expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(
        lines,
        [
            "read  ab ab  plain ab ab",
            "write 12cdef 12cdef  plain 12cdef 12cdef"
        ]
    );
}

/// IEEE 1800-2023 §13.4.1 (#3055).
#[test]
fn array_function_element_stores() {
    let result = simulate(r#"
module top;
  typedef logic [7:0] pair_t [2];
  function automatic pair_t by_element(logic [15:0] w);
    by_element[0] = w[15:8];
    by_element[1] = w[7:0];
  endfunction
  function automatic pair_t by_pattern(logic [15:0] w);
    by_pattern = '{w[15:8], w[7:0]};
  endfunction
  logic [15:0] w;
  pair_t a, p, c;
  assign a = by_element(w);
  assign p = by_pattern(w);
  always_comb c = by_element(w);
  initial begin
    w = 16'h1122;
    #1 $display("assign %h %h, assign with a pattern %h %h, always_comb %h %h", a[0], a[1], p[0], p[1], c[0], c[1]);
    w = 16'h3344;
    #1 $display("assign %h %h, assign with a pattern %h %h, always_comb %h %h", a[0], a[1], p[0], p[1], c[0], c[1]);
  end
endmodule
"#, 2000).expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(
        lines,
        [
            "assign 11 22, assign with a pattern 11 22, always_comb 11 22",
            "assign 33 44, assign with a pattern 33 44, always_comb 33 44"
        ]
    );
}

/// IEEE 1800-2023 §6.18 (#3053).
#[test]
fn typedef_local_elements() {
    let result = simulate(
        r#"
module top;
  typedef logic [7:0] bytes_t [4];
  function automatic logic [7:0] pick(logic [31:0] w, logic [1:0] i);
    bytes_t x;
    for (int j = 0; j < 4; j++) x[j] = w[8*j +: 8];
    return x[i];
  endfunction
  function automatic logic [7:0] pick_plain(logic [31:0] w, logic [1:0] i);
    logic [7:0] x [4];
    for (int j = 0; j < 4; j++) x[j] = w[8*j +: 8];
    return x[i];
  endfunction
  logic [31:0] w;
  logic [1:0] i;
  logic clk = 0;
  logic [7:0] a, c, f, p;
  assign a = pick(w, i);
  always_comb c = pick(w, i);
  always_ff @(posedge clk) f <= pick(w, i);
  assign p = pick_plain(w, i);
  initial begin
    w = 32'h44332211; i = 2;
    #1 clk = 1;
    #1 $display("assign %h, always_comb %h, always_ff %h, no typedef %h", a, c, f, p);
    $display("in a statement %h", pick(w, i));
  end
endmodule
"#,
        2000,
    )
    .expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(
        lines,
        [
            "assign 33, always_comb 33, always_ff 33, no typedef 33",
            "in a statement 33"
        ]
    );
}

/// IEEE 1800-2023 §11.6.1 (#3036).
#[test]
fn conditional_row_width() {
    let result = simulate(
        r#"
module top;
  logic [1:0][2:0][3:0] q3 = {6{4'b1110}};
  logic [2:0][3:0] q2 = {3{4'b1110}};
  logic c = 0, clk = 0, three, two, plain;
  always @(posedge clk) begin
    three <= (c ? 1'b0 : q3[1][2]) != 1'b0;
    two <= (c ? 1'b0 : q2[2]) != 1'b0;
    plain <= q3[1][2] != 1'b0;
  end
  initial begin
    #1 clk = 1;
    #1 $display("three %b, two %b, plain %b, shown %b", three, two, plain,
                (c ? 1'b0 : q3[1][2]) != 1'b0);
  end
endmodule
"#,
        2000,
    )
    .expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(lines, ["three 1, two 1, plain 1, shown 1"]);
}

/// IEEE 1800-2023 §7.4.6 (#3035).
#[test]
fn wide_negative_label() {
    let result = simulate(
        r#"
module top;
  logic [3:-4] v = 8'b0000_0010;
  logic wide, narrow;
  longint l = -3;
  int i = -3;
  logic clk = 0;
  always @(posedge clk) begin
    wide <= v[l];
    narrow <= v[i];
  end
  initial begin
    #1 clk = 1;
    #1 $display("wide %b, narrow %b, shown %b", wide, narrow, v[l]);
  end
endmodule
"#,
        2000,
    )
    .expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(lines, ["wide 1, narrow 1, shown 1"]);
}

/// IEEE 1800-2023 §11.5.1 (#3031).
#[test]
fn invalid_two_state_bits() {
    let result = simulate(
        r#"
module top;
  bit [3:0] v = 4'b1111;
  bit [-3:4] a = '1;
  logic [2:0] k = 6;
  int j = 40;
  logic clk = 0;
  logic b, c, d;
  logic [3:0] p;
  always @(posedge clk) begin
    b = v[k];
    p = v[k -: 4];
    c = a[j];
    d = v[3'bx01];
  end
  initial begin
    #1 clk = 1;
    #1 $display("%b %b %b %b", b, p, c, d);
    $finish;
  end
endmodule
"#,
        2000,
    )
    .expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(lines, ["0 0001 0 0"]);
}
