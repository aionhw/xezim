//! §23.6, §7.10.1: in a `$root` name that selects twice from a queue of
//! queues (`$root.tb.qq[$][2]`) or a fixed array (`$root.tb.m[i][2]`), the
//! first select is not a constant part of the name: `$` is the last index of
//! the queue it selects from, and a variable or a call is evaluated, the call
//! once, as in the relative name `qq[$][2]`. Covers reads in an assignment, a
//! concatenation, a comparison and `$display`, a bit- and a part-select of a
//! packed element, a queue in an instance below the top, and blocking and
//! nonblocking writes (§10.4.2). Expected values were checked on Verilator
//! 5.046, except for nonblocking writes to a queue element, which it rejects:
//! those expect what the same writes through `qq` give.

fn run(src: &str) -> Vec<String> {
    let result = xezim::simulate(src, 100_000).unwrap();
    result
        .output
        .iter()
        .map(|entry| entry.message.clone())
        .filter(|l| l.starts_with("R "))
        .collect()
}

#[test]
fn root_select_before_last_select_reads_the_selected_row() {
    let lines = run(r#"
module sub;
  int qq[$][$];
  initial begin
    qq.push_back('{1, 2});
    qq.push_back('{3, 4, 5});
  end
endmodule
module tb;
  int qq[$][$];
  bit [7:0] qv[$];
  int dst[$];
  int m[2][3];
  int i, x, calls;
  sub u();
  function automatic int next_off();
    calls++;
    return 1;
  endfunction
  initial begin
    qq.push_back('{10, 20});
    qq.push_back('{7, 8, 9});
    qv.push_back(8'h0f);
    qv.push_back(8'hf0);
    m = '{'{1, 2, 3}, '{4, 5, 6}};
    i = 1;
    #1;
    x = $root.tb.qq[$][2];
    $display("R plain %0d", x);
    $display("R selects %0d %0d %0d %0d", $root.tb.qq[$-1][0], $root.tb.qq[i][1],
             $root.tb.qq[$][$-1], $root.tb.qq[0][$]);
    dst = {$root.tb.qq[$][2], $root.tb.qq[$-1][0]};
    $display("R concat %0d %0d %0d", dst.size(), dst[0], dst[1]);
    calls = 0;
    dst = {$root.tb.qq[$ - next_off()][1]};
    $display("R concat call %0d %0d %0d", calls, dst.size(), dst[0]);
    calls = 0;
    x = $root.tb.qq[$ - next_off()][1];
    $display("R plain call %0d %0d", calls, x);
    $display("R compare %0d", $root.tb.qq[$][2] == 9);
    $display("R packed %0d %h", $root.tb.qv[$][4], $root.tb.qv[i][7:4]);
    $display("R instance %0d %0d", $root.tb.u.qq[$][2], $root.tb.u.qq[i - 1][$]);
    $display("R fixed %0d %0d", $root.tb.m[i][2], $root.tb.m[i - 1][1]);
  end
endmodule
"#);
    assert_eq!(
        lines,
        [
            "R plain 9",
            "R selects 10 8 8 20",
            "R concat 2 9 10",
            "R concat call 1 1 20",
            "R plain call 1 20",
            "R compare 1",
            "R packed 1 f",
            "R instance 5 2",
            "R fixed 6 2",
        ]
    );
}

#[test]
fn root_select_before_last_select_writes_the_selected_row() {
    let lines = run(r#"
module tb;
  int qq[$][$];
  int i, calls, once;
  int m[2][3];
  function automatic int next_off();
    calls++;
    return 1;
  endfunction
  initial begin
    qq.push_back('{10, 20});
    qq.push_back('{7, 8, 9});
    i = 1;
    $root.tb.qq[$][2] = 91;
    $root.tb.qq[i][1] = 81;
    $root.tb.qq[$-1][$] = 21;
    $root.tb.qq[$][0] += 5;
    calls = 0;
    $root.tb.qq[$ - next_off()][0] = 11;
    once = calls;
    calls = 0;
    $root.tb.qq[next_off()][2] = 70;
    $root.tb.m[i][0] = 40;
    $display("R calls %0d %0d", once, calls);
    $display("R sizes %0d %0d %0d", qq.size(), qq[0].size(), qq[1].size());
    $display("R rows %0d %0d %0d %0d %0d", qq[0][0], qq[0][1], qq[1][0], qq[1][1], qq[1][2]);
    $display("R fixed %0d %0d", m[1][0], m[0][0]);
  end
endmodule
"#);
    assert_eq!(
        lines,
        [
            "R calls 1 1",
            "R sizes 2 2 3",
            "R rows 11 21 12 81 70",
            "R fixed 40 0",
        ]
    );
}

#[test]
fn root_select_before_last_select_nonblocking_writes_the_selected_row() {
    let lines = run(r#"
module tb;
  int qq[$][$];
  int i, calls;
  int m[2][3];
  function automatic int next_off();
    calls++;
    return 1;
  endfunction
  initial begin
    qq.push_back('{10, 20});
    qq.push_back('{7, 8, 9});
    i = 1;
    calls = 0;
    $root.tb.qq[$][2] <= 91;
    $root.tb.qq[i][1] <= 81;
    $root.tb.qq[$-1][$] <= 21;
    $root.tb.qq[$ - next_off()][0] <= 11;
    $root.tb.m[i][2] <= 60;
    i = 0;
    #1;
    $display("R calls %0d", calls);
    $display("R sizes %0d %0d %0d", qq.size(), qq[0].size(), qq[1].size());
    $display("R rows %0d %0d %0d %0d %0d", qq[0][0], qq[0][1], qq[1][0], qq[1][1], qq[1][2]);
    $display("R fixed %0d %0d", m[1][2], m[0][2]);
  end
endmodule
"#);
    assert_eq!(
        lines,
        [
            "R calls 1",
            "R sizes 2 2 3",
            "R rows 11 21 7 81 91",
            "R fixed 60 0",
        ]
    );
}
