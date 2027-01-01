//! §11.5.1: in a non-indexed part-select the first bound shall address a
//! more significant bit than the second, so the bound order follows the
//! declared range direction.

use xezim::simulate;

#[test]
fn reversed_part_select_rejected_ascending_accepted() {
    for src in [
        // Descending declaration, ascending bounds.
        "module top; logic [7:0] v; logic [2:0] y; \
         initial begin v = 8'hA5; y = v[3:5]; end endmodule",
        // Ascending declaration, descending bounds.
        "module top; logic [0:7] v; logic [2:0] y; \
         initial begin v = 8'hA5; y = v[5:3]; end endmodule",
        // §11.6: 3'sb111 is -1, and the three-bit sum wraps to 1.
        "module top; logic [7:-4] v; wire [2:0] y; assign y = v[3'sb111:1]; endmodule",
        "module top; logic [7:0] v; wire [6:0] y; assign y = v[(3'd7+3'd2):7]; endmodule",
        // Continuous assignment form.
        "module top; logic [7:0] v; wire [2:0] y; assign y = v[3:5]; endmodule",
    ] {
        assert!(simulate(src, 100).is_err(), "accepted: {src}");
    }
    let src = r#"
module top;
  logic [7:0] dn = 8'hA5;
  logic [0:7] up = 8'hA5;
  logic [7:0] mem [0:3];
  initial begin
    mem[0] = 8'h3C;
    $display("S|%b|%b|%b|%b", dn[5:3], up[3:5], dn[3:3], mem[0][5:3]);
  end
endmodule
"#;
    let sim = simulate(src, 100).unwrap();
    let out: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(out, vec!["S|100|001|0|111"]);
}
