//! Performance-scaling regression checks for process/TimingWheel O(1) indices:
//! - spawning and retiring thousands of forked processes (`parent_children`)
//! - `disable fork` / `kill()` over thousands of delayed processes (`TimingWheel::remove_pid`)
//! - `is_pid_suspended` with large parked waiter queues (`PidIndexedVec` / `WaiterQueueMap`)

use std::time::Instant;
use xezim::simulate;

#[test]
fn fork_thousands_and_disable_fork_is_fast_and_exact() {
    let src = r#"
module top;
  int done = 0;
  int live_done = 0;
  initial begin : main
    for (int i = 0; i < 1500; i++) begin
      fork : fblk
        begin
          #50;
          done++;
        end
      join_none
    end
    #10;
    disable fork;
    $display("T|after_disable done=%0d", done);

    for (int i = 0; i < 1500; i++) begin
      fork
        begin
          #5;
          live_done++;
        end
      join_none
    end
    wait fork;
    $display("T|after_wait done=%0d live_done=%0d", done, live_done);
    $finish;
  end
endmodule
"#;
    let start = Instant::now();
    let sim = simulate(src, 1000).expect("simulation failed");
    let elapsed = start.elapsed();
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect();
    assert_eq!(
        lines,
        vec![
            "T|after_disable done=0",
            "T|after_wait done=0 live_done=1500",
        ]
    );
    assert!(
        elapsed.as_secs() < 10,
        "3,000-fork + disable-fork scenario took too long: {elapsed:?}"
    );
}
