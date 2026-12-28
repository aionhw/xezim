//! §11.8.1, §11.8.2: an unsigned packed-struct member makes an arithmetic
//! expression unsigned. A signed operand beside it must therefore be
//! zero-extended, even when the struct mixes 2-state and 4-state members and
//! the expression runs in a clocked nonblocking assignment.

use xezim::simulate;

#[test]
fn mixed_struct_member_unsigned_zero_extends_signed_operand() {
    const SRC: &str = r#"
module top;
  typedef struct packed { byte c; logic [9:0] u; } mixed_t;
  typedef struct packed { logic [7:0] c; logic [9:0] u; } four_t;
  mixed_t m;
  four_t f;
  logic signed [3:0] ps;
  logic clk = 0;
  logic [11:0] rm, rf, wm;

  assign wm = m.u + ps;
  always_ff @(posedge clk) begin
    rm <= m.u + ps;
    rf <= f.u + ps;
  end

  initial begin
    m.u = 100;
    f.u = 100;
    ps = -3;
    #1 clk = 1;
    #1 $display("T|clocked %0d, all 4-state %0d, continuous %0d", rm, rf, wm);
    $finish;
  end
endmodule
"#;

    let sim = simulate(SRC, 200).expect("simulate failed");
    let read = |name: &str| -> u64 {
        sim.get_signal(name)
            .unwrap_or_else(|| panic!("signal {name} not found"))
            .to_u64()
            .unwrap_or_else(|| panic!("signal {name} is X/Z"))
    };

    assert_eq!(read("rm"), 113, "mixed-struct clocked result");
    assert_eq!(read("rf"), 113, "four-state-struct clocked result");
    assert_eq!(read("wm"), 113, "mixed-struct continuous result");

    let messages: Vec<_> = sim
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|m| m.starts_with("T|"))
        .collect();
    assert_eq!(messages, ["T|clocked 113, all 4-state 113, continuous 113"]);
}
