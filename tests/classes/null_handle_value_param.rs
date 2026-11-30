//! §8.5/§8.25: reading a class HEADER value parameter through a NULL handle
//! resolves from the handle's DECLARED specialization (`vector #(3) v = null;
//! v.WIDTH` is 3), not the elaborated default the shared cell folds (which
//! would give 8 here). Class-body localparams (`LP`) resolve through the same
//! path. Before the fix, header value params had no instance copy on a null
//! handle and read back x/0, diverging from the reference simulators.

#[test]
fn null_handle_reads_declared_specialization_value_param() {
    let result = xezim::simulate(
        r#"
class vector #(int WIDTH = 8);
  localparam int LP = 6;
endclass
module t;
  initial begin
    vector#(3) v = null;
    int a, b;
    a = v.WIDTH;     // class header value parameter through null handle
    b = v.LP;        // class-body localparam through null handle
    $display("WIDTH=%0d LP=%0d", a, b);
    $finish;
  end
endmodule
"#,
        100_000,
    )
    .unwrap();
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|entry| entry.message.as_str())
        .collect();
    assert_eq!(lines, ["WIDTH=3 LP=6"]);
}