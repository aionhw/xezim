//! §9.7: a process suspended while waiting on an event control is
//! desensitized from it; `resume()` resensitizes it to the same control.
//! A trigger (or clock edge) during suspension is lost and does not
//! advance the process past the wait on resume.

use xezim::simulate;

#[test]
fn suspended_event_waiter_needs_a_new_trigger_after_resume() {
    let src = r#"
module top;
  process p;
  event e;
  int stage = 0;
  initial begin
    fork begin
      p = process::self();
      @e; stage = 1;
      @e; stage = 2;
    end join_none
    #1; p.suspend();
    #1; ->e;
    #1;
    if (stage != 0) $display("FAIL during %0d", stage);
    p.resume();
    #1;
    if (stage != 0) $display("FAIL resumed %0d", stage);
    ->e; #1;
    if (stage != 1) $display("FAIL first %0d", stage);
    ->e; #1;
    $display("STAGE|%0d", stage);
    $finish;
  end
endmodule
"#;
    let sim = simulate(src, 100).unwrap();
    let out: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(out, vec!["STAGE|2"]);
}

#[test]
fn suspended_edge_waiter_needs_a_new_edge_after_resume() {
    let src = r#"
module top;
  process p;
  logic clk = 0;
  int stage = 0;
  initial begin
    fork begin
      p = process::self();
      @(posedge clk); stage = 1;
    end join_none
    #1; p.suspend();
    #1; clk = 1;
    #1; p.resume();
    #1;
    if (stage != 0) $display("FAIL resumed %0d", stage);
    clk = 0; #1; clk = 1; #1;
    $display("STAGE|%0d", stage);
    $finish;
  end
endmodule
"#;
    let sim = simulate(src, 100).unwrap();
    let out: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(out, vec!["STAGE|1"]);
}

/// §9.4.2 and §9.7. Resume samples the current event expression.
#[test]
fn resume_follows_the_current_array_index() {
    let src = INDEXED;
    let sim = simulate(src, 100).unwrap();
    let out: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(out, ["OLD|0", "NEW|1"]);
}

/// §9.4.2 and §9.7. Resume samples the current event expression.
#[test]
fn resume_checks_the_expression_value() {
    let src = r#"
module top;
  process p;
  bit a, b;
  int stage;
  initial begin
    fork begin
      p = process::self();
      @(a & b); stage = 1;
    end join_none
    #1; p.suspend();
    #1; a = 1;
    #1; p.resume();
    #1; a = 0;
    #1; $display("SAME|%0d", stage);
    a = 1; b = 1;
    #1; $display("CHANGE|%0d", stage);
    $finish;
  end
endmodule
"#;
    let sim = simulate(src, 100).unwrap();
    let out: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(out, ["SAME|0", "CHANGE|1"]);
}

const INDEXED: &str = r#"`timescale 1ns/1ps
module top;
  process p;
  bit mem[0:1];
  int i, stage;
  initial begin
    fork begin
      p = process::self();
      @(mem[i]); stage = 1;
    end join_none
    #1; p.suspend();
    #1; i = 1;
    #1; p.resume();
    #1; mem[0] = 1;
    #1; $display("OLD|%0d", stage);
    mem[1] = 1;
    #1; $display("NEW|%0d", stage);
    $finish;
  end
endmodule
"#;

/// §9.7. An event control stays suspended across checkpoint and restore.
#[test]
fn restored_suspension_rearms_the_selected_cell() {
    use std::{fs, process::Command};
    let dir = std::env::temp_dir().join(format!("resume_cell_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("top.sv"), INDEXED).unwrap();
    for args in [["--save-at", "2ns,state.ck"], ["--restore", "state.ck"]] {
        let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .current_dir(&dir)
            .args(["--no-cache", "top.sv"])
            .args(args)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(stdout.contains("OLD|0\nNEW|1"), "{args:?}: {stdout}");
    }
    fs::remove_dir_all(dir).unwrap();
}
