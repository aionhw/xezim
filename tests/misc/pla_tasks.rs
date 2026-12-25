//! IEEE 1800-2023 §20.16 programmable logic array system tasks.
use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 1000).expect("simulate");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

/// The standard's plane example: `b1 = a1 & ~a2`, `b2 = a3`,
/// `b3 = ~a1 & ~a3`, `b4 = 1`.
#[test]
fn an_asynchronous_plane_follows_its_inputs() {
    let src = r#"
module top;
  logic [1:3] a; logic [1:4] b; logic [1:3] mem[1:4];
  initial begin
    mem[1] = 3'b10?; mem[2] = 3'b??1; mem[3] = 3'b0?0; mem[4] = 3'b???;
    $async$and$plane(mem, {a[1], a[2], a[3]}, {b[1], b[2], b[3], b[4]});
    for (int i = 0; i < 8; i++) begin
      #10 a = i;
      #0 $display("%b %b", a, b);
    end
    fork #1; join_none
    wait fork;
    #1 mem[2] = 3'b1??;
    #0 $display("%b %b", a, b);
    a = 3'b0x1;
    #0 $display("%b %b", a, b);
  end
endmodule"#;
    let want = [
        "000 0011", "001 0101", "010 0011", "011 0101", "100 1001", "101 1101", "110 0001",
        "111 0101", "111 0101", "0x1 0001",
    ];
    assert_eq!(lines(src), want);
}

#[test]
fn a_synchronous_array_is_evaluated_at_the_call() {
    let src = r#"
module arr(input logic clk, input logic [1:4] a, output logic [1:3] b);
  logic [1:4] mem[1:3];
  initial begin
    mem[1] = 4'b1100; mem[2] = 4'b0011; mem[3] = 4'b0000;
    forever @(posedge clk) $sync$or$array(mem, a, b);
  end
endmodule
module top;
  logic clk = 0; logic [1:4] a; logic [1:3] b, n;
  logic [1:4] mem[1:3];
  arr u(clk, a, b);
  initial begin
    mem[1] = 4'b1100; mem[2] = 4'b0011; mem[3] = 4'b0000;
    a = 4'b0100;
    #1 $display("%b", b);
    clk = 1;
    #1 $display("%b", b);
    a = 4'b0001; clk = 0;
    #1 $display("%b", b);
    clk = 1;
    #1 $display("%b", b);
    $sync$nand$array(mem, a, n); $display("%b", n);
    $sync$nor$array(mem, a, n); $display("%b", n);
    a = 4'b1111;
    $sync$and$array(mem, a, n); $display("%b", n);
  end
endmodule"#;
    assert_eq!(
        lines(src),
        ["xxx", "100", "100", "010", "110", "101", "111"]
    );
}
