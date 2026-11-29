//! IEEE 1800-2023 §20.15.5, Table 20-10: code 5 measures the longest wait
//! among jobs still in the queue at the time of the query.

const FIFO: &str = r#"
`timescale 1ns/1ps
module top;
  int status, job, info_id, full;

  task automatic exam(input string label, input int code);
    int value, exam_status;
    $q_exam(1, code, value, exam_status);
    $display("Q %s %0d %0d", label, value, exam_status);
  endtask

  initial begin
    $q_initialize(1, 1, 2, status);
    $display("Q init %0d", status);
    exam("empty", 5);
    $q_add(1, 100, 1, status);
    $display("Q add first %0d", status);
    #5;
    $q_add(1, 200, 2, status);
    $display("Q add second %0d", status);
    #5;
    exam("before remove", 5);
    exam("first interarrival", 2);
    full = $q_full(1, status);
    $display("Q full %0d %0d", full, status);
    $q_remove(1, job, info_id, status);
    $display("Q remove first %0d %0d %0d", job, info_id, status);
    exam("after remove", 5);
    full = $q_full(1, status);
    $display("Q room %0d %0d", full, status);
    #100;
    exam("later", 5);
    $q_add(1, 300, 3, status);
    $display("Q add third %0d", status);
    #20;
    exam("after add", 5);
    exam("length", 1);
    exam("mean interarrival", 2);
    exam("maximum length", 3);
    $q_remove(1, job, info_id, status);
    $display("Q remove second %0d %0d %0d", job, info_id, status);
    #1;
    $q_remove(1, job, info_id, status);
    $display("Q remove third %0d %0d %0d", job, info_id, status);
    exam("drained", 5);
    exam("drained length", 1);
    exam("shortest wait", 4);
    exam("average wait", 6);
    $finish;
  end
endmodule
"#;

const LIFO: &str = r#"
`timescale 1ns/1ps
module top;
  int status, job, info_id, value;
  initial begin
    $q_initialize(1, 2, 2, status);
    $q_add(1, 100, 1, status);
    #5;
    $q_add(1, 200, 2, status);
    #5;
    $q_remove(1, job, info_id, status);
    $display("Q remove newest %0d %0d %0d", job, info_id, status);
    $q_exam(1, 5, value, status);
    $display("Q after remove %0d %0d", value, status);
    #40;
    $q_exam(1, 5, value, status);
    $display("Q later %0d %0d", value, status);
    $q_remove(1, job, info_id, status);
    $display("Q remove oldest %0d %0d %0d", job, info_id, status);
    $q_exam(1, 5, value, status);
    $display("Q drained %0d %0d", value, status);
    $finish;
  end
endmodule
"#;

const TWO_QUEUES: &str = r#"
module coarse;
  timeunit 10ns;
  timeprecision 1ns;
  int status, job, info_id, value;
  initial begin
    $q_initialize(2, 1, 2, status);
    $q_add(2, 201, 1, status);
    #1;
    $q_add(2, 202, 2, status);
    #1;
    $q_remove(2, job, info_id, status);
    $q_exam(2, 5, value, status);
    $display("Q coarse after remove %0d %0d", value, status);
    #10;
    $q_exam(2, 5, value, status);
    $display("Q coarse later %0d %0d", value, status);
  end
endmodule

module top;
  timeunit 1ns;
  timeprecision 1ps;
  coarse other();
  int status, job, info_id, value;
  initial begin
    $q_initialize(1, 1, 2, status);
    $q_add(1, 101, 1, status);
    #5;
    $q_add(1, 102, 2, status);
    #5;
    $q_remove(1, job, info_id, status);
    $q_exam(1, 5, value, status);
    $display("Q fine after remove %0d %0d", value, status);
    #100;
    $q_exam(1, 5, value, status);
    $display("Q fine later %0d %0d", value, status);
    #20;
    $finish;
  end
endmodule
"#;

fn check_output(src: &str, expected: &[&str]) {
    let sim = xezim::simulate(src, 1_000_000).expect("simulate stochastic queue");
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|entry| entry.message.as_str())
        .filter(|line| line.starts_with("Q "))
        .collect();
    assert_eq!(lines, expected);
}

#[test]
fn fifo_wait_advances_after_remove_and_add() {
    // §20.15.1–.6: FIFO removal order, table 20-10 statistics, and status.
    // Empty code 5 uses xezim's -1 sentinel. Removed jobs waited 10, 125, and 21.
    check_output(
        FIFO,
        &[
            "Q init 0",
            "Q empty -1 0",
            "Q add first 0",
            "Q add second 0",
            "Q before remove 10 0",
            "Q first interarrival 5 0",
            "Q full 1 0",
            "Q remove first 100 1 0",
            "Q after remove 5 0",
            "Q room 0 0",
            "Q later 105 0",
            "Q add third 0",
            "Q after add 125 0",
            "Q length 2 0",
            "Q mean interarrival 55 0",
            "Q maximum length 2 0",
            "Q remove second 200 2 0",
            "Q remove third 300 3 0",
            "Q drained -1 0",
            "Q drained length 0 0",
            "Q shortest wait 10 0",
            "Q average wait 52 0",
        ],
    );
}

#[test]
fn lifo_wait_tracks_the_oldest_remaining_job() {
    check_output(
        LIFO,
        &[
            "Q remove newest 200 2 0",
            "Q after remove 10 0",
            "Q later 50 0",
            "Q remove oldest 100 1 0",
            "Q drained -1 0",
        ],
    );
}

#[test]
fn independent_queues_use_their_scopes_time_units() {
    // §3.14.2: query queue 1 at 110 ns and queue 2 at 120 ns.
    check_output(
        TWO_QUEUES,
        &[
            "Q fine after remove 5 0",
            "Q coarse after remove 1 0",
            "Q fine later 105 0",
            "Q coarse later 11 0",
        ],
    );
}
