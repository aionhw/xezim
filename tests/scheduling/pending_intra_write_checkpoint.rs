//! IEEE 1800-2023 §9.4.5: `PendingIntraWrite` carried on `ProcCont` /
//! `EventWaiter` / `TimingWheel` across blocking delays, multi-event repeats,
//! nonblocking intra-event controls (without virtual PIDs), and checkpoints.
use std::{fs, process::Command};

const SRC: &str = r#"
`timescale 1ns/1ns
module top;
  logic clk = 0;
  always #5 clk = ~clk;

  class Box;
    event ev;
    int prop = 0;
  endclass
  Box b;

  int src = 10;
  int r_delay = 0;
  int r_ev = 0;
  int r_rep = 0;
  int r_nba_ev = 0;
  int r_nba_rep = 0;
  int r_obj_ev = 0;
  int r_obj_rep = 0;
  int r_prop_vc = 0;
  int r_list = 0;
  logic e1 = 0, e2 = 0, en = 0;

  initial begin
    b = new;
    fork
      begin
        src = 11;
        r_delay = #8 src;
      end
      begin
        src = 22;
        r_ev = @(posedge clk) src;
      end
      begin
        src = 33;
        r_rep = repeat(3) @(posedge clk) src;
      end
      begin
        src = 44;
        r_nba_ev <= @(posedge clk) src;
        src = 55;
        r_nba_rep <= repeat(2) @(posedge clk) src;
        src = 66;
        r_obj_ev <= @(b.ev) src;
        src = 77;
        r_prop_vc <= @(b.prop) src;
        src = 88;
        r_obj_rep <= repeat(2) @(b.ev) src;
        src = 99;
        r_list <= @(posedge e1 or posedge e2 iff en) src;
      end
    join_none
    #1;
    src = 9999; // parked waiters must retain their captured RHS values
    #1;
    b.prop = 1;
    -> b.ev;
    // t=2->12: checkpoint taken mid-flight at 6ns while r_delay, r_rep, r_nba_rep, r_obj_rep are pending
    #10;
    -> b.ev;
    #2;
    e1 = 1; // en==0: guard blocks
    #2;
    en = 1;
    e2 = 1; // fires
    #20;
    $display("RESULT d=%0d ev=%0d rep=%0d nba_ev=%0d nba_rep=%0d obj_ev=%0d obj_rep=%0d prop_vc=%0d list=%0d",
             r_delay, r_ev, r_rep, r_nba_ev, r_nba_rep, r_obj_ev, r_obj_rep, r_prop_vc, r_list);
    $finish;
  end
endmodule
"#;

#[test]
fn checkpoint_preserves_pending_intra_writes_byte_identical() {
    let dir = std::env::temp_dir().join(format!(
        "xezim_pending_intra_ckpt_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let src = dir.join("top.sv");
    fs::write(&src, SRC).unwrap();
    let ck = dir.join("state.ckpt");

    let mut outputs = Vec::new();
    for extra in [
        vec![],
        vec!["--save-at".to_string(), format!("6ns,{}", ck.display())],
        vec!["--restore".to_string(), ck.display().to_string()],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["--no-cache", "-s", "top"])
            .arg(&src)
            .args(extra)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(out.status.success(), "{stdout}{stderr}");
        let res_line = stdout
            .lines()
            .find(|l| l.starts_with("RESULT "))
            .unwrap_or_else(|| panic!("missing RESULT line:\n{stdout}\n{stderr}"))
            .to_string();
        assert_eq!(
            res_line,
            "RESULT d=11 ev=22 rep=33 nba_ev=44 nba_rep=55 obj_ev=66 obj_rep=88 prop_vc=77 list=99"
        );
        outputs.push(res_line);
    }
    assert_eq!(outputs[0], outputs[1]);
    assert_eq!(outputs[0], outputs[2]);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn nba_intra_event_arms_immediately_for_same_slot_triggers() {
    let src = r#"
`timescale 1ns/1ns
module top;
  logic a = 0, e = 0;
  event ev;
  logic b = 0;
  initial begin
    a <= @(posedge e) 1;
    e = 1;
    b <= @(ev) 1;
    ->ev;
    #5;
    $display("OUT a=%0d b=%0d", a, b);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate failed");
    assert_eq!(
        sim.get_signal("a")
            .or_else(|| sim.get_signal("top.a"))
            .and_then(|v| v.to_u64()),
        Some(1)
    );
    assert_eq!(
        sim.get_signal("b")
            .or_else(|| sim.get_signal("top.b"))
            .and_then(|v| v.to_u64()),
        Some(1)
    );
}
