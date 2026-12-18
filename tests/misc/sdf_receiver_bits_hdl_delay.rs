//! IEEE 1800-2023 §10.3.3, §32.4.4: a continuous assignment with its own delay
//! that drives a port SDF annotates bit by bit keeps that delay on the bits the
//! SDF file leaves unannotated.

use std::process::Command;

#[test]
fn unannotated_receiver_bits_keep_the_drivers_delay() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("sdf_receiver_bits_hdl_delay");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.sv"),
        r#"`timescale 1ps/1ps
module recv(input [4:6] a);
endmodule
module t;
  reg [4:6] v = 0;
  assign #5 r.a = v;
  recv r();
  initial begin
    $sdf_annotate("d.sdf", t);
    #100 v = 3'b111;
    #100 $finish;
  end
  always @(r.a) if ($time > 0) $display("T| %0d ps a=%b", $time, r.a);
endmodule
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("d.sdf"),
        r#"(DELAYFILE (DESIGN "t") (TIMESCALE 1ps)
  (CELL (CELLTYPE "t") (INSTANCE)
    (DELAY (ABSOLUTE (INTERCONNECT v[6] r.a[6] (30))))))"#,
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "t.sv"])
        .output()
        .expect("run xezim");
    let text = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<_> = text.lines().filter(|l| l.starts_with("T|")).collect();
    // The unannotated bits 4 and 5 change 5 ps after `v`, not with it; bit 6
    // adds its 30 ps interconnect delay.
    assert_eq!(
        lines,
        ["T| 5 ps a=00x", "T| 35 ps a=000", "T| 105 ps a=110", "T| 135 ps a=111"],
        "{text}"
    );
}
