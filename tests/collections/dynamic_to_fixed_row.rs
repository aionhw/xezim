//! §7.6: a dynamic array or queue assigned to a fixed-size subarray copies
//! left-to-right (`A[1] = B` is the LRM's example); a size mismatch is a
//! run-time error and no operation is performed.

use xezim::simulate;

#[test]
fn dynamic_and_queue_copy_into_fixed_row() {
    let src = r#"
module top;
  int A[2][100:1];
  int B[];
  int Q[$];
  int C[2][3:1];
  initial begin
    B = new[100];
    B[0] = 42;
    B[99] = 7;
    A[1] = B;
    $display("D|%0d %0d", A[1][100], A[1][1]);
    Q = '{1, 2, 3};
    C[1] = Q;
    $display("Q|%0d %0d %0d", C[1][3], C[1][2], C[1][1]);
    B = new[2];
    B[0] = 9;
    B[1] = 8;
    A[1] = B;
    $display("M|%0d %0d", A[1][100], A[1][1]);
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("array assignments are legal");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.contains('|'))
        .collect();
    assert_eq!(got, ["D|42 7", "Q|1 2 3", "M|42 7"], "{:?}", sim.output);
}
