//! §4.4.2, §16.14.1: what the action block of a concurrent assertion writes,
//! assigns, forces or triggers reaches its readers in the same time slot.

use std::process::Command;

fn lines(name: &str, src: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("xezim_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tb.sv");
    std::fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "top", path.to_str().unwrap(), "--no-cache"])
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with('T') || l.starts_with("S "))
        .map(str::to_string)
        .collect()
}

#[test]
fn a_lone_action_wakes_an_edge() {
    let src = r#"
module top;
  logic clk = 0, err = 0; wire w = err; int hits = 0;
  assert property (@(posedge clk) 0) else err = 1;
  always @(posedge err) hits++;
  initial begin #5 clk = 1; #4 $display("T err %b w %b hits %0d", err, w, hits); $finish; end
endmodule
"#;
    assert_eq!(lines("assert_action_lone", src), ["T err 1 w 1 hits 1"]);
}

/// Verilator's values.
#[test]
fn every_kind_of_action_reaches_its_readers_in_the_slot() {
    let src = r#"
module child(input logic [7:0] d, output wire [7:0] q); assign q = d; endmodule
module top;
  logic clk = 0, a = 0;
  logic f1 = 0, p1 = 0, n1 = 0, t1 = 0, s1 = 0;
  wire wf = f1, wp = p1, wn = n1, wt = t1, ws = s1;
  logic vf, lf; logic [7:0] src = 8'h5a, n; wire [7:0] q, cq;
  int ef = 0, en = 0, et = 0, ev = 0, fl = 0; event e;
  assign n = src;
  assign q = n;
  child u(.d(n), .q(cq));
  always_comb vf = f1;
  always_latch if (clk) lf = f1;
  task tk; t1 = 1; endtask
  assert property (@(posedge clk) a) else f1 = 1;
  assert property (@(posedge clk) !a) p1 = 1;
  assert property (@(posedge clk) a) else n1 <= 1;
  assert property (@(posedge clk) a) else tk();
  assert property (@(posedge clk) a) else force n = 8'h12;
  assert property (@(posedge clk) a) else -> e;
  always @(posedge f1) ef++;
  always @(posedge n1) en++;
  always @(posedge t1) et++;
  always @(e) ev++;
  always_ff @(posedge wf) fl <= fl + 1;
  initial begin wait (wf); s1 = 1; end
  task show(string tag);
    $display("%s w %b%b%b%b%b v %b%b q %h %h | %0d %0d %0d %0d %0d", tag, wf, wp, wn, wt, ws, vf, lf, q, cq, ef, en, et, ev, fl);
  endtask
  initial begin
    #5 clk = 1;
    $strobe("S w %b%b%b%b q %h %h", wf, wp, wn, wt, q, cq);
    #1 show("T1");
    a = 1; clk = 0; release n;
    #1 show("T2");
    #1 clk = 1;
    #1 show("T3");
    $finish;
  end
endmodule
"#;
    assert_eq!(
        lines("assert_action_kinds", src),
        [
            "S w 1111 q 12 12",
            "T1 w 11111 v 11 q 12 12 | 1 1 1 1 1",
            "T2 w 11111 v 11 q 5a 5a | 1 1 1 1 1",
            "T3 w 11111 v 11 q 5a 5a | 1 1 1 1 1",
        ]
    );
}
