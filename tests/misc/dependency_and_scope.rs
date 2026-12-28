#[test]
fn loop_shadow() {
    let result = xezim::simulate(
        r#"module top;
  logic [7:0] w = 8'h11;
  logic [7:0] r, s;
  function automatic logic [7:0] f(input logic [7:0] a);
    return w + a;
  endfunction
  always_comb begin
    r = 0;
    for (int w = 0; w < 2; w++) r += f(8'(w));
  end
  always_comb begin
    s = 0;
    for (int i = 0; i < 2; i++) s += f(8'(i));
  end
  initial begin
    #1 $display("r=%h s=%h", r, s);
    w = 8'h22;
    #1 $display("r=%h s=%h", r, s);
    $finish;
  end
endmodule
"#,
        1000,
    )
    .unwrap();
    let output = result
        .output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(output.contains("r=23 s=23"), "{output}");
    assert!(output.contains("r=45 s=45"), "{output}");
}

#[test]
fn package_task() {
    let result = xezim::simulate(
        r#"package p;
  typedef struct packed {logic [3:0] a, b;} s_t;
  s_t cfg = 8'h5a;
  task automatic wr(input int x); cfg.a = x; endtask
endpackage
module top;
  import p::wr;
  p::s_t cfg = 8'h11;
  initial begin
    wr(9);
    $display("%h %h", p::cfg, cfg);
  end
endmodule
"#,
        1000,
    )
    .unwrap();
    let output = result
        .output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(output.contains("9a 11"), "{output}");
}

#[test]
fn package_store() {
    let result = xezim::simulate(
        r#"package p;
  int s = 1;
  logic [7:0] v = 8'h11;
endpackage
module sub;
  int s = 2;
  logic [7:0] v = 8'h22;
  initial begin
    p::s = 4;
    p::v[7:4] = 4'h5;
    #1 $display("%0d %h | %0d %h", s, v, p::s, p::v);
    $finish;
  end
endmodule
module top;
  sub u();
endmodule
"#,
        1000,
    )
    .unwrap();
    let output = result
        .output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(output.contains("2 22 | 4 51"), "{output}");
}

#[test]
fn large_cells() {
    let result=xezim::simulate(r#"module top;
  logic [7:0] d, below_out, above_out;
  logic [7:0] below [0:99999];
  logic [7:0] above [0:100000];
  assign below[5] = d;
  assign below_out = below[5];
  assign above[5] = d;
  assign above_out = above[5];
  initial
    for (int i = 1; i <= 3; i++) begin
      d = 8'h11 * i;
      #1 $display("d=%h below[5]=%h below_out=%h above[5]=%h above_out=%h", d, below[5], below_out, above[5], above_out);
    end
endmodule
"#,1000).unwrap();
    let output = result
        .output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(output.contains("above_out=11"), "{output}");
    assert!(output.contains("above_out=22"), "{output}");
    assert!(output.contains("above_out=33"), "{output}");
}

#[test]
fn priority() {
    let result = xezim::simulate(
        r#"module top;
  int n = 0, a = 0;
  function automatic int f(int v); n++; return v; endfunction
  function automatic void t();
    n = 0;
    priority if (f(0)) a = 1; else if (f(1)) a = 2; else if (f(1)) a = 3;
    $display("priority n=%0d a=%0d", n, a);
    n = 0;
    priority if (f(1) && n == 1) a = 1; else a = 2;
    $display("priority n=%0d a=%0d", n, a);
  endfunction
  initial t();
endmodule
"#,
        1000,
    )
    .unwrap();
    let output = result
        .output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(output.contains("priority n=2 a=2"), "{output}");
    assert!(output.contains("priority n=1 a=1"), "{output}");
}

#[test]
fn matches() {
    let result = xezim::simulate(
        r#"module top;
  typedef union tagged { int A; int B; } u_t;
  u_t v; int f_n = 0, g_n = 0, a = 0;
  function automatic bit f(int x); f_n++; return 1; endfunction
  function automatic bit g(int x); g_n++; return 1; endfunction
  initial begin
    v = tagged A 5;
    case (v) matches
      tagged A .n &&& f(n): a = 1;
      tagged A .n &&& g(n): a = 2;
      default: a = 3;
    endcase
    $display("f=%0d g=%0d a=%0d", f_n, g_n, a);
  end
endmodule
"#,
        1000,
    )
    .unwrap();
    let output = result
        .output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(output.contains("f=1 g=0 a=1"), "{output}");
}

#[test]
fn rows() {
    let result = xezim::simulate(
        r#"module top;
  int q [3][$], d [3][];
  int one [$];
  int i = 1, k = 0;
  int from_q, from_d, from_one;
  always_comb from_q = q[i][k];
  always_comb from_d = d[i][k];
  always_comb from_one = one[k];
  initial begin
    foreach (q[x]) q[x] = '{1, 2};
    foreach (d[x]) d[x] = '{3, 4};
    one = '{5, 6};
    #1 k = 1;
    #1 $display("%0d %0d %0d", from_q, from_d, from_one);
    q[1][1] = 20;
    d[1][1] = 40;
    one[1] = 60;
    #1 $display("%0d %0d %0d", from_q, from_d, from_one);
  end
endmodule
"#,
        1000,
    )
    .unwrap();
    let output = result
        .output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(output.contains("2 4 6"), "{output}");
    assert!(output.contains("20 40 60"), "{output}");
}

#[test]
fn row_insert() {
    let result = xezim::simulate(
        r#"module top;
  logic [7:0] q [4][$]; int i = 7, j = 2;
  wire [7:0] net_q; logic [7:0] from_q;
  assign net_q = q[j][i];
  always_comb from_q = q[j][i];
  initial begin
    repeat (20) q[2].push_back(1);
    #1 $display("%h %h", net_q, from_q);
    $finish;
  end
endmodule
"#,
        1000,
    )
    .unwrap();
    let output = result
        .output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(output.contains("01 01"), "{output}");
}
