use xezim::simulate;

/// IEEE 1800-2023 §16.12 (#738).
#[test]
fn not_binds_after_intersection() {
    let result = simulate(
        r#"
module top; logic clk = 0, a, b; int p1 = 0, f1 = 0, p2 = 0, f2 = 0;
  always #5 clk = ~clk;
  assert property (@(posedge clk) not a intersect b) p1++; else f1++;
  assert property (@(posedge clk) not (a intersect b)) p2++; else f2++;
  initial begin
    {a, b} = 2'b00;
    for (int i = 0; i < 8; i++) begin @(negedge clk); {a, b} = 2'(i); end
    @(negedge clk) $display("%0d %0d, %0d %0d", p1, f1, p2, f2); $finish;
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
    assert_eq!(lines, ["7 2, 7 2"]);
}

/// IEEE 1800-2023 §14 (#792).
#[test]
fn escaped_clocking_event() {
    let result = simulate(
        r#"
module top;
  reg \clk = 0, plain = 0;
  reg [3:0] d = 5;
  clocking cb @(posedge \clk ); input d; endclocking
  clocking cp @(posedge plain); input d; endclocking
  always @(cb) $display("escaped %0d", cb.d);
  always @(cp) $display("plain %0d", cp.d);
  initial begin #5 \clk = 1; plain = 1; #1 $finish; end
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
    let mut lines = lines;
    lines.sort_unstable();
    assert_eq!(lines, ["escaped 5", "plain 5"]);
}

/// IEEE 1800-2023 §28 (#795).
#[test]
fn gated_switch_chain() {
    let result = simulate(
        r#"
module top;
  wire x, y, z; reg en = 1, d = 1;
  assign z = d;
  tranif1 t1 (x, y, en);
  tranif1 t2 (y, z, en);
  initial #1 $display("%b%b%b", x, y, z);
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
    assert_eq!(lines, ["111"]);
}

/// IEEE 1800-2023 §16 (#739).
#[test]
fn parenthesized_event_argument() {
    let result = simulate(
        r#"
module top; logic clk, rst, a;
  property q(event e); @(e) a; endproperty
  assert property (q((clk or posedge rst)));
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
    assert!(lines.is_empty());
}

/// IEEE 1800-2023 §16 (#3064).
#[test]
fn qualified_assertion_reads() {
    let result = simulate(
        r#"
module top;
  logic clk = 0, ck2 = 0;
  always #5 clk = ~clk;
  always #20 ck2 = ~ck2;

  logic [3:0] d = 0, last;
  always @(posedge clk) d <= d + 1;

  // Samples `d` at every fourth edge of `clk`; `last` keeps the same value.
  clocking cb @(posedge ck2);
    input #1step d;
  endclocking
  always @(posedge ck2) last <= d;

  class S;
    static logic [3:0] d = 5;
  endclass

  int c [2][2];
  assert property (@(negedge clk) $time < 40 || cb.d == last) c[0][0]++; else c[0][1]++;
  assert property (@(negedge clk) S::d == 5) c[1][0]++; else c[1][1]++;

  initial begin
    #402;
    $display("cb.d == last: %0d passed, %0d failed", c[0][0], c[0][1]);
    $display("S::d == 5: %0d passed, %0d failed", c[1][0], c[1][1]);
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
    assert_eq!(
        lines,
        [
            "cb.d == last: 40 passed, 0 failed",
            "S::d == 5: 40 passed, 0 failed"
        ]
    );
}

/// IEEE 1800-2023 §16 (#3065).
#[test]
fn runtime_virtual_binding() {
    let result = simulate(
        r#"
interface bus(input logic clk);
  logic [3:0] d = 0;
  always @(posedge clk) d <= d + 1;
endinterface

module top;
  logic clk = 0;
  always #5 clk = ~clk;

  // Counts like `b.d`, so both have the same value before each edge.
  logic [3:0] n = 0;
  always @(posedge clk) n <= n + 1;

  bus b(clk);
  virtual bus w = b;
  virtual bus v;
  initial v = b;

  int c [2][2];
  assert property (@(posedge clk) w.d == n) c[0][0]++; else c[0][1]++;
  assert property (@(posedge clk) v.d == n) c[1][0]++; else c[1][1]++;

  initial begin
    #402;
    $display("bound where declared: %0d passed, %0d failed", c[0][0], c[0][1]);
    $display("bound at run time: %0d passed, %0d failed", c[1][0], c[1][1]);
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
    assert_eq!(
        lines,
        [
            "bound where declared: 40 passed, 0 failed",
            "bound at run time: 40 passed, 0 failed"
        ]
    );
}

/// IEEE 1800-2023 §16 (#3065).
#[test]
fn sample_handle_before_rebind() {
    let result = simulate(
        r#"
interface bus;
  logic [3:0] d;
endinterface

module top;
  logic clk = 0;
  always #5 clk = ~clk;

  bus a(), b();
  initial begin
    a.d = 3;
    b.d = 9;
  end

  int n = 0;
  virtual bus v = a;
  always @(posedge clk) begin
    n <= n + 1;
    if (n == 3) v = b;
  end

  // `v` is `b` from the edge at 35 on, so the edge at 45 is the first to see 9.
  assert property (@(posedge clk) v.d[3:0] == (n < 4 ? 3 : 9))
    $display("%0t passed", $time);
  else
    $display("%0t failed", $time);

  initial #58 $finish;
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
            "5 passed",
            "15 passed",
            "25 passed",
            "35 passed",
            "45 passed",
            "55 passed"
        ]
    );
}
