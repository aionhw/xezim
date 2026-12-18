//! §4.4.2.7 / §4.5 / §24.3.1: a program process that executes `#0` resumes
//! in the Re-Inactive region, which is drained before the Re-NBA region,
//! where the program's nonblocking assignments take effect. The `#0`
//! continuation was left in the active set's Inactive queue, and so ran only
//! after the slot's NBA commit: a program process parked on its own NBA
//! (`nba <= x; @(nba)`, UVM 1.1d's `uvm_wait_for_nba_region`, used by
//! `try_next_item`) resumed before another program process's `#0; #0;`
//! chain had run, and a `#0` after a program NBA already saw the NBA.

use xezim::simulate;

fn lines(src: &str, max_time: u64) -> Vec<String> {
    simulate(src, max_time)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

/// B's `#0; #0;` chain (Re-Inactive) completes before A's NBA (Re-NBA)
/// wakes A.
#[test]
fn program_zero_delay_chain_runs_before_program_nba() {
    let src = r#"
program p;
  int nba; bit flag; event e;
  task wait_nba(); int next_nba; next_nba++; nba <= next_nba; @(nba); endtask
  initial begin
    #1;
    ->e;
    wait_nba();
    $display("program: flag=%0d after the NBA wait", flag);
  end
  initial begin @e; #0; #0; flag = 1; end
endprogram
"#;
    assert_eq!(lines(src, 100), ["program: flag=1 after the NBA wait"]);
}

/// Inside a program, `#0` comes before the program's own NBA update; in a
/// module, the Inactive region comes before the NBA region the same way.
#[test]
fn program_zero_delay_precedes_own_nba() {
    let src = r#"
program p;
  int x, y;
  initial begin
    #1; x <= 1; #0 $display("prog: after #0 x=%0d", x);
    #1 $display("prog: next step x=%0d", x);
    #1; y <= 1; #0; #0; $display("prog: after #0 #0 y=%0d", y);
  end
endprogram
module m;
  int x;
  initial begin
    #1; x <= 1; #0 $display("mod: after #0 x=%0d", x);
  end
endmodule
"#;
    assert_eq!(
        lines(src, 100),
        [
            "mod: after #0 x=0",
            "prog: after #0 x=0",
            "prog: next step x=1",
            "prog: after #0 #0 y=0",
        ]
    );
}
