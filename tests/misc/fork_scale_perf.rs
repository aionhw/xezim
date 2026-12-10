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

#[test]
fn deep_call_frames_fork_cow_and_unmodified_skip_is_fast_and_exact() {
    let src = r#"
module top;
  int shared_sum = 0;

  task automatic deep_fork(int depth, ref int acc);
    int v0 = depth * 10 + 0, v1 = depth * 10 + 1, v2 = depth * 10 + 2, v3 = depth * 10 + 3;
    int v4 = depth * 10 + 4, v5 = depth * 10 + 5, v6 = depth * 10 + 6, v7 = depth * 10 + 7;
    int v8 = depth * 10 + 8, v9 = depth * 10 + 9, v10 = depth * 10 + 10, v11 = depth * 10 + 11;
    int v12 = depth * 10 + 12, v13 = depth * 10 + 13, v14 = depth * 10 + 14, v15 = depth * 10 + 15;
    if (depth > 0) begin
      deep_fork(depth - 1, acc);
    end else begin
      int leaf_flag = 1;
      for (int i = 0; i < 400; i++) begin
        fork
          begin
            #1;
            #1;
            if ((v0 + v15 + v8 + leaf_flag) == (0 + 15 + 8 + 2)) begin
              acc++;
            end
          end
        join_none
      end
      #1;
      leaf_flag = 2; // Parent mutates after children parked: must be visible via sync & CoW-isolated from baseline
      wait fork;
      $display("T|acc=%0d v=%0d", acc, v0 + v1 + v2 + v3 + v4 + v5 + v6 + v7 + v8 + v9 + v10 + v11 + v12 + v13 + v14 + v15);
    end
  endtask

  initial begin
    deep_fork(10, shared_sum);
    $display("T|final_sum=%0d", shared_sum);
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
            "T|acc=400 v=120",
            "T|final_sum=400",
        ]
    );
    assert!(
        elapsed.as_secs() < 10,
        "deep-call-frame 400-fork CoW scenario took too long: {elapsed:?}"
    );
}
