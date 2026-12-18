//! §23.3.2.2: a named connection to a port the module does not have is an
//! error. It was reported for an instance at module level only; inside a
//! generate loop or a generate `if` the connection was dropped and the
//! design ran. A branch that is not generated is not checked.
use xezim::simulate;

#[test]
fn bad_named_port_in_generated_instances_is_an_error() {
    let err = simulate(
        r#"
module m(input a, output y); assign y = a; endmodule
module top;
  wire a = 1; wire [1:0] y, z;
  for (genvar i = 0; i < 1; i++) begin : g
    m u1 (.a(a), .y(y[1]), .nosuch(z[1]));
  end
  if (1) begin : h
    m u2 (.a(a), .y(y[0]), .nosuch(z[0]));
  end
endmodule
"#,
        100,
    )
    .err()
    .expect("a connection to a missing port must be an error");
    assert_eq!(
        err.matches("port 'nosuch' is not a port of module 'm'").count(),
        2,
        "{err}"
    );
}

#[test]
fn bad_named_port_in_a_branch_not_generated_is_not_checked() {
    let sim = simulate(
        r#"
module m(input a, output y); assign y = a; endmodule
module top;
  wire a = 1; wire y, z;
  if (0) begin : h
    m u2 (.a(a), .y(y), .nosuch(z));
  end else begin : e
    m u3 (.a(a), .y(y));
  end
  initial #1 $display("T|y=%b", y);
endmodule
"#,
        100,
    )
    .expect("simulate");
    assert!(sim.output.iter().any(|l| l.message == "T|y=1"));
}
