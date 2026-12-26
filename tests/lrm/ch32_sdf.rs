//! IEEE 1800-2023 clause 32: backannotation using SDF.

use crate::harness::{Order, check_files};

// §32: SDF annotation: $sdf_annotate IOPATH rise/fall (min:typ:max)
#[test]
fn c32_sdf_iopath_rise_fall() {
    check_files(
        "32_sdf_iopath_rise_fall",
        include_str!("sv/32_sdf_iopath_rise_fall.sv"),
        "c32_sdf",
        Order::Exact,
        &["T|32|t=8000 y=0", "T|32|t=25000 y=1", "T|32|t=48000 y=0"],
        &[],
        &[],
        &["32_sdf_iopath_rise_fall.sdf"],
    );
}

/// IEEE 1497 / IEEE 1800-2023 §32 (xezim-core#330): backslash escapes in SDF
/// instance and interconnect names (`g\.u\[0\]\.b`) are unescaped under
/// `(DIVIDER .)` as well as `(DIVIDER /)`, so IOPATH and INTERCONNECT delays
/// annotate onto escaped identifiers.
#[test]
fn c32_sdf_dot_divider_escaped_instance_and_interconnect_330() {
    use std::path::PathBuf;
    use std::process::Command;

    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("sdf_dot_divider_330");
    std::fs::create_dir_all(&dir).unwrap();
    let sdf_iopath = dir.join("ic_dot.sdf");
    let sdf_ic = dir.join("ic_wire.sdf");
    let sv = dir.join("tb.sv");

    std::fs::write(
        &sdf_iopath,
        "\
(DELAYFILE (SDFVERSION \"3.0\") (DESIGN \"dut\") (DIVIDER .) (TIMESCALE 1ns)
 (CELL (CELLTYPE \"buf1\") (INSTANCE g\\.u\\[0\\]\\.b) (DELAY (ABSOLUTE (IOPATH A X (3:3:3) (3:3:3)))))
)
",
    )
    .unwrap();
    std::fs::write(
        &sdf_ic,
        "\
(DELAYFILE (SDFVERSION \"3.0\") (DESIGN \"dut\") (DIVIDER .) (TIMESCALE 1ns)
 (CELL (CELLTYPE \"dut\") (INSTANCE) (DELAY (ABSOLUTE (INTERCONNECT u1.X g\\.u\\[0\\]\\.b.A (3:3:3) (3:3:3)))))
)
",
    )
    .unwrap();
    std::fs::write(
        &sv,
        "\
`timescale 1ns/1ps
module buf1(input A, output X);
  buf (X, A);
  specify (A => X) = (0.1, 0.1); endspecify
endmodule
module dut(input a, output x);
  wire n;
  buf1 u1(.A(a), .X(n));
  buf1 \\g.u[0].b (.A(n), .X(x));
endmodule
module tb;
  reg a = 0; wire x;
  dut d(.a(a), .x(x));
  initial $sdf_annotate(\"SDF_FILE\", d);
  initial begin
    #10 a = 1;
    #2 $display(\"t12 x=%b\", x);
    #2 $display(\"t14 x=%b\", x);
    #4 $display(\"t18 x=%b\", x);
    $finish;
  end
endmodule
",
    )
    .unwrap();

    for (label, sdf_name) in [("iopath", "ic_dot.sdf"), ("interconnect", "ic_wire.sdf")] {
        let sv_case = dir.join(format!("tb_{label}.sv"));
        let src = std::fs::read_to_string(&sv)
            .unwrap()
            .replace("SDF_FILE", sdf_name);
        std::fs::write(&sv_case, src).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .current_dir(&dir)
            .args([
                "--simulate",
                "-s",
                "tb",
                "--no-cache",
                sv_case.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        let mut text = String::from_utf8_lossy(&output.stdout).to_string();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        assert!(output.status.success(), "{label} run failed:\n{text}");
        assert!(
            text.contains("t12 x=0") && text.contains("t14 x=1") && text.contains("t18 x=1"),
            "{label} delay not annotated:\n{text}"
        );
        assert!(
            !text.contains("matched no path"),
            "{label} had unmatched SDF path:\n{text}"
        );
    }
}

/// §32.4.4: INTERCONNECT lists rise before fall, including a zero rise.
#[test]
fn c32_interconnect_separate_rise_fall() {
    check_files(
        "32_interconnect",
        r#"
`timescale 1ns/1ps
`celldefine
module bufc(output Z, input I);
  buf (Z, I);
  specify (I => Z) = (0, 0); endspecify
endmodule
`endcelldefine
module top;
  reg a = 0;
  wire n, m, k, u, v, w;
  bufc u1(n,a), u2(u,n), v1(m,a), v2(v,m), w1(k,a), w2(w,k);
  initial begin
    $sdf_annotate("32_interconnect.sdf", top);
    #1 a = 1; #1 a = 0; #1 $finish;
  end
  always @(u) if ($realtime >= 1) $display("T|u %0t", $realtime);
  always @(v) if ($realtime >= 1) $display("T|v %0t", $realtime);
  always @(w) if ($realtime >= 1) $display("T|w %0t", $realtime);
endmodule
"#,
        "top",
        Order::Exact,
        &[
            "T|w 1000", "T|u 1010", "T|v 1030", "T|v 2010", "T|w 2020", "T|u 2030",
        ],
        &[],
        &["+maxdelays"],
        &["32_interconnect.sdf"],
    );
}
