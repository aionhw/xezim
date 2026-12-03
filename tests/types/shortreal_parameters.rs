//! IEEE 1800-2023 §6.12, §6.20.2, §6.20.4 (#1687): a `shortreal` parameter
//! or localparam is of type `shortreal` and holds an IEEE 754 binary32 value,
//! so `0.1` reads back widened as `64'h3fb99999a0000000`, not the binary64
//! `64'h3fb999999999999a`. That holds for the default, every kind of override
//! and every declaration form, and for every constant computed from it.
//!
//! The expected values follow the LRM: the reference simulator keeps binary64
//! precision for `shortreal` parameters (and for `shortreal` variables).

use std::process::Command;
use xezim::simulate;

const F01: &str = "3fb99999a0000000";
const F02: &str = "3fc99999a0000000";
const D01: &str = "3fb999999999999a";

/// The `CHECK` lines, in any order (the processes all run at time 0).
fn check_output(src: &str, expected: &[&str]) {
    let sim = simulate(src, 10_000).expect("simulate failed");
    let mut actual: Vec<_> = sim
        .output
        .iter()
        .filter_map(|line| line.message.trim().strip_prefix("CHECK "))
        .collect();
    let mut expected = expected.to_vec();
    actual.sort_unstable();
    expected.sort_unstable();
    assert_eq!(actual, expected);
}

/// The issue's reproducer: a real localparam computed from a shortreal one.
#[test]
fn localparam_widened_to_real() {
    let src = r#"
module top;
  localparam shortreal S = 0.1;
  localparam real W = S;
  initial $display("CHECK %h %h", $realtobits(W), $realtobits(S));
endmodule
"#;
    check_output(src, &[&format!("{F01} {F01}")]);
}

/// §6.20.2: the declared type converts the default and every override of a
/// header parameter: named, positional and `defparam` (§23.10).
#[test]
fn header_parameter_and_overrides() {
    let src = r#"
module child #(parameter shortreal P = 0.1, parameter shortreal Q = 0.1);
  localparam real WP = P;
  initial $display("CHECK %m %h %h %h", $realtobits(P), $realtobits(Q), $realtobits(WP));
endmodule
module top;
  child #(.P(0.2)) named();
  child #(0.2, 0.2) ordered();
  child dflt();
  child dp();
  defparam dp.Q = 0.2;
endmodule
"#;
    check_output(
        src,
        &[
            &format!("top.named {F02} {F01} {F02}"),
            &format!("top.ordered {F02} {F02} {F02}"),
            &format!("top.dflt {F01} {F01} {F01}"),
            &format!("top.dp {F01} {F02} {F01}"),
        ],
    );
}

/// §6.18: a typedef of `shortreal` in a package, in `$unit` and in the
/// module, and a body `parameter` overridden by `defparam`.
#[test]
fn typedef_and_package_forms() {
    let src = r#"
typedef shortreal unit_sr_t;
package pk;
  typedef shortreal sr_t;
  localparam sr_t PL = 0.1;
  localparam shortreal PS = 0.2;
endpackage
module child;
  typedef shortreal local_t;
  localparam unit_sr_t U = 0.1;
  localparam local_t L = 0.2;
  parameter shortreal B = 0.1;
  initial $display("CHECK %m %h %h %h", $realtobits(U), $realtobits(L), $realtobits(B));
endmodule
module top;
  localparam real PL = pk::PL;
  localparam real PS = pk::PS;
  child c();
  defparam c.B = 0.2;
  initial $display("CHECK %h %h", $realtobits(PL), $realtobits(PS));
endmodule
"#;
    check_output(
        src,
        &[&format!("{F01} {F02}"), &format!("top.c {F01} {F02} {F02}")],
    );
}

/// §6.20.2, §7.4: each element of an unpacked shortreal array parameter is a
/// binary32 value, in a module body and in a child instance, and a constant
/// comparison reads the rounded element.
#[test]
fn unpacked_array_elements() {
    let src = r#"
module child;
  localparam shortreal A[2] = '{0.1, 0.2};
  localparam real R = A[1];
  initial $display("CHECK %m %h %h %h %0d", $realtobits(A[0]), $realtobits(A[1]),
                   $realtobits(R), A[0] > 0.1);
endmodule
module top;
  localparam shortreal T[2] = '{0.1, 0.2};
  localparam real R = T[0];
  child c();
  initial $display("CHECK %h %h", $realtobits(T[1]), $realtobits(R));
endmodule
"#;
    check_output(
        src,
        &[
            &format!("{F02} {F01}"),
            &format!("top.c {F01} {F02} {F02} 1"),
        ],
    );
}

/// §13.4.3: a constant function's `localparam shortreal`, folded into a
/// module localparam, and a non-parameterized class's constant (§8.23).
#[test]
fn constant_function_and_class_constant() {
    let src = r#"
class C;
  localparam shortreal CLS_S = 0.1;
endclass
function automatic real cf();
  localparam shortreal L = 0.1;
  return L;
endfunction
module top;
  localparam real F = cf();
  localparam real K = C::CLS_S;
  initial $display("CHECK %h %h %h", $realtobits(F), $realtobits(K), $realtobits(C::CLS_S));
endmodule
"#;
    check_output(src, &[&format!("{F01} {F01} {F01}")]);
}

/// The controls of the issue keep binary64: a `real` or untyped localparam,
/// and a `shortreal'` cast still rounds.
#[test]
fn real_and_untyped_controls() {
    let src = r#"
module top;
  localparam real R = 0.1;
  localparam U = 0.1;
  localparam real X = shortreal'(0.1);
  initial $display("CHECK %h %h %h", $realtobits(R), $realtobits(U), $realtobits(X));
endmodule
"#;
    check_output(src, &[&format!("{D01} {D01} {F01}")]);
}

/// `-gNAME=VAL` sets the default of a `shortreal` parameter, which rounds
/// like any other value assigned to it.
#[test]
fn command_line_default() {
    let dir = std::env::temp_dir().join(format!("xezim_shortreal_g_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("shortreal_g.sv");
    std::fs::write(
        &file,
        r#"
module child #(parameter shortreal P = 0.1);
  initial $display("CHECK %m %h", $realtobits(P));
endmodule
module top #(parameter shortreal TP = 0.1);
  localparam real W = TP;
  child u();
  initial $display("CHECK %h", $realtobits(W));
endmodule
"#,
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--no-cache")
        .arg("-gP=0.2")
        .arg("-gTP=0.2")
        .arg(&file)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut lines: Vec<_> = stdout
        .lines()
        .filter_map(|l| l.trim().strip_prefix("CHECK "))
        .collect();
    lines.sort_unstable();
    assert_eq!(lines, [F02.to_string(), format!("top.u {F02}")], "{stdout}");
}
