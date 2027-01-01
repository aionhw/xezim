//! §11.6.1, §11.8.1, §26.3: `pkg::NAME` has the sign, the width and the type
//! of that package's constant, when the scope that writes it imports a
//! constant of the same name and another type or declares one itself.
//! Interpreted code took them from the bare name, so `ps::K < 2` compared the
//! bits of a signed `ps::K` with the sign of the imported `pu::K`. The
//! expected rows are Verilator 5.046's.

use std::path::PathBuf;
use std::process::Command;

/// `WRITTEN` is the package that the rows name, `SCOPE` what the module
/// imports or declares.
const DESIGN: &str = r#"
`timescale 1ns/1ns
package ps;
  parameter logic signed [7:0] K = -8'sd1;
  parameter int W = -5;
  typedef enum logic signed [3:0] {A = -4'sd3} e_t;
  typedef struct packed { logic signed [7:0] x; logic [3:0] y; } s_t;
  parameter s_t S = '{x: -8'sd15, y: 4'd9};
  parameter int F = 7;
endpackage
package pu;
  parameter logic [15:0] K = 16'hfff0;
  parameter logic [3:0] W = 4'd13;
  typedef enum logic [5:0] {A = 6'd61} e_t;
  typedef struct packed { logic [3:0] y; logic [15:0] x; } s_t;
  parameter s_t S = '{y: 4'd3, x: 16'hfff1};
  parameter real F = 7.0;
endpackage

module top;
  SCOPE
  logic signed [15:0] s = 2;
  logic signed [31:0] v;
  function automatic bit less(); return WRITTEN::K < s; endfunction
  class C;
    function int sum(); return WRITTEN::K + 16'sd3; endfunction
  endclass
  C c = new;
  initial begin
    $display("T less %b %b %b %b", WRITTEN::K < 8'sd2, WRITTEN::W < s, s > WRITTEN::A, WRITTEN::S.x < 0);
    $display("T sum %0d %0d %0d %0d", WRITTEN::K + 32'sd0, 32'sd0 + WRITTEN::W, WRITTEN::A + s, WRITTEN::S.x + 32'sd0);
    $display("T choice %0d %0d", 1 ? WRITTEN::K : s, 0 ? s : WRITTEN::A);
    $display("T shift %0d %0d", (WRITTEN::K + WRITTEN::K) >> 1, (WRITTEN::A + WRITTEN::A) >> 1);
    $display("T power %0d %0d", WRITTEN::W ** 2, WRITTEN::A ** 2);
    $display("T real %0.2f", WRITTEN::F / 2);
    v = 5;
    v += WRITTEN::K;
    $display("T add %0d", v);
    case (WRITTEN::K) 32'shffffffff: $display("T case signed"); default: $display("T case unsigned"); endcase
    if (WRITTEN::A < 0) $display("T if negative"); else $display("T if positive");
    $display("T function %b method %0d", less(), c.sum());
    $display("T bare %b %0d %0d", K < 8'sd2, K + 16'sd0, A + 16'sd0);
  end
endmodule
"#;

/// The rows for `ps::`, all but the last, which reads the scope's own names.
const SIGNED: [&str; 10] = [
    "T less 1 1 1 1",
    "T sum -1 -5 -1 -15",
    "T choice -1 -3",
    "T shift 127 5",
    "T power 25 -7",
    "T real 3.00",
    "T add 4",
    "T case signed",
    "T if negative",
    "T function 1 method 2",
];

/// The rows for `pu::`.
const UNSIGNED: [&str; 10] = [
    "T less 0 0 0 0",
    "T sum 65520 13 63 65521",
    "T choice 65520 61",
    "T shift 32752 29",
    "T power 9 9",
    "T real 3.50",
    "T add 65525",
    "T case unsigned",
    "T if positive",
    "T function 0 method 65523",
];

/// The `T` rows of the design in four modes.
#[track_caller]
fn check(name: &str, written: &str, scope: &str, rows: &[&str], bare: &str) {
    let dir = std::env::temp_dir().join(format!("xezim_own_type_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the design's folder");
    let source: PathBuf = dir.join("t.sv");
    let text = DESIGN.replace("WRITTEN", written).replace("SCOPE", scope);
    std::fs::write(&source, text).expect("write the design");
    let mut want = rows.to_vec();
    want.push(bare);
    for (key, value) in [
        ("XEZIM_COMPILE_METHODS", "1"),
        ("XEZIM_COMPILE_METHODS", "0"),
        ("XEZIM_METHOD_TIER", "0"),
        ("XEZIM_TWO_STATE", "0"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["--simulate", "-s", "top", "--no-cache"])
            .arg(&source)
            .current_dir(&dir)
            .env(key, value)
            .output()
            .expect("run xezim");
        let text = String::from_utf8_lossy(&output.stdout);
        let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T ")).collect();
        assert_eq!(got, want, "{key}={value}:\n{text}");
        assert!(output.status.success(), "{key}={value}:\n{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_signed_constant_beside_an_imported_unsigned_one() {
    check(
        "signed",
        "ps",
        "import pu::*;",
        &SIGNED,
        "T bare 0 65520 61",
    );
}

#[test]
fn an_unsigned_constant_beside_an_imported_signed_one() {
    check(
        "unsigned",
        "pu",
        "import ps::*;",
        &UNSIGNED,
        "T bare 1 -1 -3",
    );
}

#[test]
fn a_signed_constant_beside_the_module_s_own_unsigned_one() {
    let own = "localparam bit [2:0] K = 7, W = 6, A = 5, S = 4; localparam real F = 9.0;";
    check("own_unsigned", "ps", own, &SIGNED, "T bare 0 7 5");
}

#[test]
fn an_unsigned_constant_beside_the_module_s_own_signed_one() {
    let own =
        "localparam logic signed [19:0] K = -1, W = -2, A = -3, S = -4; localparam int F = 9;";
    check("own_signed", "pu", own, &UNSIGNED, "T bare 1 -1 -3");
}
