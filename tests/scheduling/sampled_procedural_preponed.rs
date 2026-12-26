//! IEEE 1800-2017 §16.9.3 / §16.5.1: `$sampled(e)` is the value of `e` in the
//! Preponed region of the current time slot in procedural code too, not its
//! value after an update earlier in the slot. xezim returned the current
//! value outside assertions.
use xezim::simulate;

fn text(src: &str) -> String {
    let sim = simulate(src, 100_000).unwrap_or_else(|e| panic!("{e}"));
    sim.output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn sampled_in_an_always_block_reads_the_preponed_value() {
    let out = text(
        r#"
module t;
  logic clk = 0; always #5 clk = !clk;
  int k = 7;
  always @(posedge clk) begin
    k = k + 1;
    $display("%0t k=%0d sampled=%0d", $time, k, $sampled(k));
  end
  initial #17 $finish;
endmodule
"#,
    );
    assert!(out.contains("5 k=8 sampled=7"), "{out}");
    assert!(out.contains("15 k=9 sampled=8"), "{out}");
}

#[test]
fn sampled_in_initial_blocks_functions_and_aggregates() {
    let out = text(
        r#"
module t;
  logic clk = 0; always #5 clk = !clk;
  int k = 7;
  int mem [4] = '{10, 20, 30, 40};
  int q[$];
  int i = 1;
  typedef struct packed { logic [7:0] a; logic [7:0] b; } st_t;
  st_t s = '{a: 1, b: 2};
  function automatic int fs();
    return $sampled(k);
  endfunction
  always @(posedge clk) begin
    k = k + 1;
    mem[i] = mem[i] + 1;
    s.a = s.a + 1;
    q.push_back(k);
    $display("%0t smem=%0d sa=%0d sq0=%0d fs=%0d", $time, $sampled(mem[i]), $sampled(s.a), $sampled(q[0]), fs());
  end
  initial begin
    $display("t0 sk=%0d", $sampled(k));
    #12 k = 100;
    $display("12 k=%0d sk=%0d", k, $sampled(k));
  end
  initial #17 $finish;
endmodule
"#,
    );
    for want in [
        "t0 sk=7",
        "5 smem=20 sa=1 sq0=0 fs=7",
        "12 k=100 sk=8",
        "15 smem=21 sa=2 sq0=8 fs=100",
    ] {
        assert!(out.contains(want), "missing `{want}` in:\n{out}");
    }
}

#[test]
fn sampled_in_program_initial() {
    let out = text(r#"
program automatic p;
  int k = 7;
  initial begin
    #5 k = 9;
    $display("program %0d %0d", k, $sampled(k));
  end
endprogram
module top; p u(); endmodule
"#);
    assert!(out.contains("program 9 7"), "{out}");
}

/// §6.21: a static variable of a block or a task keeps its value from one
/// slot to the next, and has a Preponed value too, in each instance and for
/// each element of a static array.
#[test]
fn sampled_of_a_static_variable_of_a_block() {
    let out = text(
        r#"
module sub(input logic clk);
  always @(posedge clk) begin static int n = 5; n = n + 1; $display("sub %0d %0d", $sampled(n), n); end
endmodule
module t;
  logic clk = 0; always #5 clk = !clk;
  sub s1(clk);
  always @(posedge clk) begin : bk
    static int n = 4; static logic [7:0] m[2] = '{1, 2};
    n += 1; m[1] += 1;
    $display("blk %0d %0d / %0d %0d", $sampled(n), n, $sampled(m[1]), m[1]);
    $display("sum %0d", $sampled(n + 1));
  end
  task tk(); static int c = 2; c++; $display("task %0d %0d", $sampled(c), c); endtask
  always @(posedge clk) begin begin static int z = 9; z++; $display("nest %0d %0d", $sampled(z), z); end tk(); end
  initial begin static int q = 7; #5 q = 8; $display("init %0d %0d", $sampled(q), q); #1 $display("init %0d", $sampled(q)); end
  initial #17 $finish;
endmodule
"#,
    );
    for want in [
        "sub 5 6", "sub 6 7", "blk 4 5 / 2 3", "blk 5 6 / 3 4", "sum 5", "sum 6", "task 2 3",
        "task 3 4", "nest 9 10", "nest 10 11", "init 7 8", "init 8",
    ] {
        assert!(out.lines().any(|l| l == want), "missing `{want}` in:\n{out}");
    }
}
