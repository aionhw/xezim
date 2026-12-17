//! §7.4.2: `a[N]` with a parameter `N` declares N elements. With no type
//! named `N` in scope it is not an associative `[key_t]` dimension, so a
//! function or task formal declared that way takes a copy of the actual's
//! elements, called procedurally or from a continuous assignment.
#[test]
fn parameter_sized_array_formal_copies_the_actual() {
    let result = xezim::simulate(
        r#"
module t;
  localparam N = 3;
  logic [7:0] m[N][N];
  int v[N], w[N];
  function automatic logic [71:0] pack(input logic [7:0] a[N][N]);
    foreach (a[i, j]) pack[(i*N+j)*8 +: 8] = a[i][j];
  endfunction
  function automatic int sum(input int a[N]);
    sum = 0;
    foreach (a[i]) sum += a[i];
  endfunction
  task automatic twice(input int a[N], output int b[N]);
    foreach (a[i]) b[i] = 2 * a[i];
  endtask
  wire [71:0] cont = pack(m);
  initial begin
    foreach (m[i, j]) m[i][j] = 8'(i*N + j + 1);
    foreach (v[i]) v[i] = 10 * (i + 1);
    twice(v, w);
    #1 $display("%h %h", pack(m), cont);
    $display("%0d %0d %0d %0d", sum(v), w[0], w[1], w[2]);
    m[0][0] = 8'haa;
    #1 $display("%h", cont);
  end
endmodule
"#,
        100,
    )
    .unwrap();
    let lines: Vec<_> = result.output.iter().map(|e| e.message.as_str()).collect();
    // Verilator 5.038 prints the same.
    assert_eq!(
        lines,
        [
            "090807060504030201 090807060504030201",
            "60 20 40 60",
            "0908070605040302aa"
        ]
    );
}

/// §7.4.2, §23.10, §26.3: the size may be an instance's overridden parameter
/// or an imported package parameter, and a formal keyed by a type stays an
/// associative array (§7.8).
#[test]
fn parameter_sized_array_formal_in_scope() {
    let result = xezim::simulate(
        r#"
package pk;
  parameter P = 2;
endpackage
module m #(parameter N = 2) (output int r);
  int a[N];
  function automatic int s(input int x[N]);
    s = 0;
    foreach (x[i]) s += x[i] * (i + 1);
  endfunction
  initial begin
    foreach (a[i]) a[i] = i + 1;
    #1 r = s(a);
  end
endmodule
module t;
  import pk::*;
  int r2, r4;
  int b[P];
  int c[string];
  function automatic int f(input int x[P]);
    f = x[0] - x[1];
  endfunction
  function automatic int g(input int x[string]);
    g = x.num() * 100 + x["k"];
  endfunction
  m u2(.r(r2));
  m #(.N(4)) u4(.r(r4));
  initial begin
    b[0] = 9; b[1] = 4;
    c["k"] = 7; c["j"] = 1;
    #2 $display("%0d %0d %0d %0d", r2, r4, f(b), g(c));
  end
endmodule
"#,
        100,
    )
    .unwrap();
    let lines: Vec<_> = result.output.iter().map(|e| e.message.as_str()).collect();
    // Verilator 5.038 prints the same.
    assert_eq!(lines, ["5 30 5 207"]);
}
