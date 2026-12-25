//! IEEE 1800-2017 §16.14.6.1: an automatic variable a procedural concurrent
//! assertion reads, the loop variable of an enclosing `for` included, takes
//! the value it had when the instance was queued, in the action blocks as
//! in the property. The property read the captured value, but the action
//! blocks looked the name up after the procedure had left its scope and
//! printed x.
use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100_000).unwrap_or_else(|e| panic!("{e}"));
    let mut out: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    out.sort();
    out
}

#[test]
fn loop_variable_in_action_blocks_is_the_captured_value() {
    let out = lines(
        r#"
module t;
  logic clk = 0; always #5 clk = !clk;
  logic [3:0] a = 4'b0101;
  always @(posedge clk) begin
    for (int i = 0; i < 4; i++) begin
      ap: assert property (a[i])
        $display("%0t pass i=%0d", $time, i);
      else
        $display("%0t fail i=%0d", $time, i);
    end
  end
  initial #12 $finish;
endmodule
"#,
    );
    for want in ["5 pass i=0", "5 fail i=1", "5 pass i=2", "5 fail i=3"] {
        assert!(out.iter().any(|l| l == want), "missing `{want}` in {out:?}");
    }
}

#[test]
fn action_only_automatics_and_multicycle_attempts_keep_their_values() {
    let out = lines(
        r#"
module t;
  logic clk = 0; always #5 clk = !clk;
  logic [3:0] a = 4'b0101;
  logic [3:0] b = 4'b1111;
  always @(posedge clk) begin
    for (int i = 0; i < 2; i++) begin
      automatic int j = i * 10;
      ap1: assert property (a[i]) $display("%0t p1 i=%0d j=%0d", $time, i, j);
                                else $display("%0t f1 i=%0d j=%0d", $time, i, j);
      ap2: assert property (b[i] |=> b[i]) $display("%0t p2 i=%0d", $time, i);
    end
  end
  initial #22 $finish;
endmodule
"#,
    );
    for want in [
        "5 p1 i=0 j=0",
        "5 f1 i=1 j=10",
        "15 p1 i=0 j=0",
        "15 f1 i=1 j=10",
        "15 p2 i=0",
        "15 p2 i=1",
    ] {
        assert!(out.iter().any(|l| l == want), "missing `{want}` in {out:?}");
    }
}

#[test]
fn restore_pending_action_locals() {
    let path = std::env::temp_dir().join(format!("xezim-action-{}", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("check.sv"), r#"
`timescale 1ns/1ns
module tb;
  bit clk; always #5 clk = !clk;
  always @(posedge clk) begin
    for (int i=0; i<2; i++) begin
      ap: assert property (1 |=> 1) $display("capture %0t %0d", $time, i);
    end
  end
  initial #19 $finish;
endmodule
"#).unwrap();
    for args in [["--save-at", "9ns,t.ckpt"], ["--restore", "t.ckpt"]] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
            .current_dir(&path)
            .args(["--simulate", "--no-cache", "check.sv"])
            .args(args)
            .output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{out:?}");
        for i in 0..2 {
            assert!(text.contains(&format!("capture 15 {i}")), "{text}");
        }
    }
    std::fs::remove_dir_all(path).unwrap();
}
