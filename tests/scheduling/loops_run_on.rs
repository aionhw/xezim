//! §4.7, §9.3.2: a process goes on until it waits or ends. A loop whose body
//! may wait is unrolled through the native stack, which has to unwind after
//! some hundred turns (some dozen in a `forever`) that did not wait. The
//! process went to the back of the event queue then, so every process queued
//! for that time ran in the middle of the loop. §4.7 allows a simulator to
//! interleave processes, but no other point of xezim did it, and a
//! `fork...join_none` child started before its parent blocked, which §9.3.2
//! rules out. Now the process goes on once the stack has unwound.

use std::process::Command;

fn lines(src: &str) -> Vec<String> {
    xezim::simulate(src, 100_000)
        .expect("simulate")
        .output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// Run with `XEZIM_STALL_LIMIT` set to `limit`, or unset: whether the run
/// succeeded, and all its output.
fn run_with_stall_limit(name: &str, src: &str, limit: Option<&str>) -> (bool, String) {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("loops_run_on");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--no-cache", "--simulate", "-s", "top"])
        .arg(&path)
        .env_remove("XEZIM_STALL_LIMIT")
        .envs(limit.map(|l| ("XEZIM_STALL_LIMIT", l)));
    let out = cmd.output().unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

/// Two processes wake on the same edge. "watcher" must never find "worker" in
/// the middle of a loop, whichever of the two starts first; the wait in each
/// body is never reached.
#[test]
fn no_loop_form_is_interrupted() {
    let got = lines(
        r#"
module top;
  bit clk, busy;
  int n, form, seen, ends;
  int a[];

  task automatic never(int i);
    if (i < 0) #1;
  endtask

  initial begin : worker
    int i;
    forever begin
      @(posedge clk);
      busy = 1;
      i = 0;
      case (form)
        0: for (int k = 0; k < n; k++) begin never(k); i++; end
        1: while (i < n) begin if (i < 0) #1; i++; end
        2: do begin never(i); i++; end while (i < n);
        3: repeat (n) begin never(i); i++; end
        4: foreach (a[k]) begin never(k); i++; end
        5: forever begin never(i); i++; if (i == n) break; end
        6: forever begin int k; k = i; never(k); i = k + 1; if (i == n) break; end
        7: for (int k = 0; k < n; k++) begin wait (busy) never(k); i++; end
      endcase
      if (i == n) ends++;
      busy = 0;
    end
  end

  initial begin : watcher
    forever begin
      @(posedge clk);
      if (busy) seen++;
    end
  end

  initial begin
    int len[7] = '{1, 32, 33, 299, 300, 301, 2000};
    for (form = 0; form < 8; form++) begin
      seen = 0;
      ends = 0;
      foreach (len[k]) begin
        n = len[k];
        a = new[n];
        repeat (4) begin
          #5 clk = 1;
          #5 clk = 0;
        end
      end
      $display("T|form %0d: interrupted %0d, complete %0d of 28", form, seen, ends);
    end
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "form 0: interrupted 0, complete 28 of 28",
            "form 1: interrupted 0, complete 28 of 28",
            "form 2: interrupted 0, complete 28 of 28",
            "form 3: interrupted 0, complete 28 of 28",
            "form 4: interrupted 0, complete 28 of 28",
            "form 5: interrupted 0, complete 28 of 28",
            "form 6: interrupted 0, complete 28 of 28",
            "form 7: interrupted 0, complete 28 of 28",
        ]
    );
}

/// The loop calls only a function, which can never wait. A class that is never
/// used has a task of the same name that does.
#[test]
fn a_function_named_like_a_waiting_task_runs_on() {
    let got = lines(
        r#"
class port;
  task get();
    #1;
  endtask
endclass
class server;
  int k;
  function void get();
    k++;
  endfunction
endclass
module top;
  bit clk, busy;
  int seen;
  server s = new;
  initial forever begin
    @(posedge clk);
    busy = 1;
    for (int i = 0; i < 1000; i++) s.get();
    busy = 0;
  end
  initial forever begin
    @(posedge clk);
    if (busy) seen++;
  end
  initial begin
    repeat (6) begin
      #5 clk = 1;
      #5 clk = 0;
    end
    $display("T|interrupted %0d, calls %0d", seen, s.k);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(got, ["interrupted 0, calls 6000"]);
}

/// "mover" takes an item from one queue and puts it in another, and "flush"
/// empties both. Neither waits after the edge, so in either order both queues
/// are empty afterwards.
#[test]
fn an_item_in_a_long_loop_does_not_survive_a_flush() {
    let got = lines(
        r#"
module top;
  bit clk;
  int rxq[$], txq[$], left;

  task automatic never(int i);
    if (i < 0) #1;
  endtask

  initial begin : mover
    int item;
    forever begin
      @(posedge clk);
      if (rxq.size() > 0) begin
        item = rxq.pop_front();
        for (int i = 0; i < item; i++) never(i);
        txq.push_back(item);
      end
    end
  end

  initial begin : flush
    forever begin
      @(posedge clk);
      rxq.delete();
      txq.delete();
    end
  end

  initial begin
    int n[8] = '{10, 100, 310, 310, 1000, 1000, 5000, 5000};
    foreach (n[k]) begin
      rxq.push_back(n[k]);
      #5 clk = 1;
      #1 left += rxq.size() + txq.size();
      #4 clk = 0;
    end
    $display("T|items that survived the flush: %0d", left);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(got, ["items that survived the flush: 0"]);
}

/// `break`, `continue`, `return` and `disable` leave a long loop where they
/// should (§9.6.2, §12.8), and a wait that a late turn reaches is taken.
#[test]
fn jumps_and_late_waits_in_a_long_loop() {
    let got = lines(
        r#"
module top;
  bit clk, busy;
  int seen, r, m;
  localparam int N = 1000;

  task automatic never(int i);
    if (i < 0) #1;
  endtask
  task automatic find(int at, output int got);
    int local_sum;
    for (int i = 0; i < N; i++) begin
      never(i);
      local_sum += i;
      if (i == at) begin
        got = local_sum;
        return;
      end
    end
    got = -1;
  endtask

  initial begin : worker
    @(posedge clk); busy = 1;
    for (int i = 0; i < N; i++) begin never(i); if (i == 700) break; r = i; end
    $display("T|break %0d", r); busy = 0;
    @(posedge clk); busy = 1; r = 0;
    for (int i = 0; i < N; i++) begin never(i); if (i % 2) continue; r++; end
    $display("T|continue %0d", r); busy = 0;
    @(posedge clk); busy = 1;
    find(700, r);
    $display("T|return %0d", r); busy = 0;
    @(posedge clk); busy = 1;
    begin : blk
      for (int i = 0; i < N; i++) begin never(i); r = i; if (i == 700) disable blk; end
      r = -1;
    end
    $display("T|disable %0d", r); busy = 0;
    @(posedge clk); busy = 1; r = 0;
    for (int i = 0; i < 40; i++) begin
      for (int j = 0; j < 40; j++) begin never(j); if (j == 30) break; r++; end
      if (i == 35) break;
    end
    $display("T|nested %0d", r); busy = 0;
    @(posedge clk); busy = 1; r = 0; m = 0;
    forever begin
      m++;
      if (m == 500) break;
      if (m % 3) continue;
      never(m);
      r++;
    end
    $display("T|forever %0d", r); busy = 0;
    @(posedge clk); r = 0;
    for (int i = 0; i < N; i++) begin
      busy = 1;
      never(i);
      r++;
      busy = 0;
      if (i == 600) @(posedge clk);
      if (i == 700) #3;
    end
    $display("T|wait %0d at %0t", r, $time);
    #1 $display("T|interrupted %0d", seen);
    $finish;
  end
  initial forever begin
    @(posedge clk);
    if (busy) seen++;
  end
  initial forever #5 clk = ~clk;
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "break 699",
            "continue 500",
            "return 245350",
            "disable 700",
            "nested 1080",
            "forever 166",
            "wait 1000 at 78",
            "interrupted 0",
        ]
    );
}

/// §9.3.2: a `fork...join_none` child starts when its parent blocks or ends.
/// `disable fork` (§9.6.3) and `kill` (§9.7) inside the loop leave nothing of
/// the children and of the process behind.
#[test]
fn a_child_does_not_start_inside_its_parents_loop() {
    let got = lines(
        r#"
module top;
  int kids, during, joined;
  bit busy;
  process p;

  task automatic never(int i);
    if (i < 0) #1;
  endtask

  initial begin
    for (int i = 0; i < 1000; i++) begin
      never(i);
      if (i % 250 == 100) fork
        automatic int k = i;
        kids += k;
      join_none
      if (kids != 0) during++;
    end
    $display("T|children that started inside the loop: %0d", during);
    #1 $display("T|sum after the parent waited: %0d", kids);

    // each turn waits for its child
    for (int i = 0; i < 400; i++) begin
      never(i);
      fork
        joined++;
      join
    end
    $display("T|joined %0d", joined);

    // disable fork inside the loop: the children never run
    kids = 0;
    for (int i = 0; i < 1000; i++) begin
      never(i);
      if (i == 50) fork
        kids++;
        begin #1 kids++; end
      join_none
      if (i == 700) disable fork;
    end
    #5 $display("T|children left after disable fork: %0d", kids);

    // a process that kills itself inside the loop does not go on
    kids = 0;
    fork begin
      p = process::self();
      for (int i = 0; i < 1000; i++) begin
        never(i);
        if (!busy) kids = i;
        if (i == 700) begin
          p.kill();
          busy = 1;
          #0;
        end
      end
      kids = -1;
    end join
    $display("T|killed at %0d", kids);
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "children that started inside the loop: 0",
            "sum after the parent waited: 1900",
            "joined 400",
            "children left after disable fork: 0",
            "killed at 700",
        ]
    );
}

/// A `foreach` over two dimensions with a delay runs on the native stack of its
/// process, and the other processes run nested in it meanwhile. Three of them
/// have long loops there, and the outer process has one before and after.
#[test]
fn long_loops_run_nested_in_another_process() {
    let got = lines(
        r#"
module top;
  bit go, busy;
  int m[2][3], a, b[3], seen;

  task automatic never(int i);
    if (i < 0) #1;
  endtask
  function automatic void enter();
    if (busy) seen++;
    busy = 1;
  endfunction

  initial begin
    @(posedge go);
    enter();
    for (int i = 0; i < 1000; i++) begin never(i); a++; end
    busy = 0;
    foreach (m[i, j]) #2;
    enter();
    for (int i = 0; i < 1000; i++) begin never(i); a++; end
    busy = 0;
    $display("T|outer %0d at %0t", a, $time);
  end
  for (genvar g = 0; g < 3; g++) begin : inner
    initial begin
      @(posedge go);
      forever begin
        enter();
        for (int i = 0; i < 700; i++) begin never(i); b[g]++; end
        busy = 0;
        if (b[g] == 4200) break;
        #2;
      end
    end
  end
  initial begin
    #10 go = 1;
    #40 $display("T|inner %0d %0d %0d, interrupted %0d", b[0], b[1], b[2], seen);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        ["outer 2000 at 22", "inner 4200 4200 4200, interrupted 0"]
    );
}

/// The same nesting, and one of the nested processes, in a long loop, kills the
/// outer one and with it itself (§9.7): neither gets past its statement, and
/// the third process completes its loop.
#[test]
fn a_child_kills_the_process_it_runs_nested_in() {
    let got = lines(
        r#"
module top;
  bit go;
  int m[2][2], steps, other;
  process p;

  task automatic never(int i);
    if (i < 0) #1;
  endtask

  always @(posedge go) begin
    p = process::self();
    fork
      begin
        #1;
        for (int i = 0; i < 1000; i++) begin
          never(i);
          steps++;
          if (i == 700) p.kill();
        end
        $display("T|BAD: the killed child went on");
      end
    join_none
    foreach (m[i, j]) #2;
    $display("T|BAD: the killed parent went on");
  end

  initial begin
    @(posedge go);
    #1;
    for (int i = 0; i < 1000; i++) begin
      never(i);
      other++;
    end
    $display("T|other loop %0d at %0t", other, $time);
  end

  initial begin
    #10 go = 1;
    #20 $display("T|steps %0d", steps);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(got, ["other loop 1000 at 11", "steps 701"]);
}

/// §9.2.3: no event loop runs any more that could go on with a `final`
/// procedure, which lost the rest of a long loop and what follows it.
#[test]
fn a_final_block_runs_to_its_end() {
    let got = lines(
        r#"
class port;
  task get();
    #1;
  endtask
endclass
class server;
  int k;
  function void get();
    k++;
  endfunction
endclass
module top;
  server s = new;
  initial #5 $finish;
  final begin
    for (int i = 0; i < 1000; i++) s.get();
    $display("T|final 1: %0d", s.k);
  end
  final $display("T|final 2");
endmodule
"#,
    );
    assert_eq!(got, ["final 1: 1000", "final 2"]);
}

/// The specialization of a static task, `this` of a method and their locals are
/// still in place after a long loop (§8.25, §8.11).
#[test]
fn scopes_survive_the_unwinding() {
    let got = lines(
        r#"
class store #(int W = 1);
  static int total;
  static task fill(int n);
    int sum;
    for (int i = 0; i < n; i++) begin
      if (i < 0) #1;
      sum += W;
    end
    total += sum;
    $display("T|fill W=%0d sum=%0d total=%0d", W, sum, total);
  endtask
endclass
class item;
  int id;
  int q[$];
  function new(int id);
    this.id = id;
  endfunction
  task run(int n);
    foreach (q[i]) begin
      if (q[i] < 0) #1;
      id += q[i];
    end
    repeat (n) begin
      if (id < 0) #1;
      id++;
    end
    $display("T|run id=%0d", id);
  endtask
endclass
module top;
  item a = new(1), b = new(2);
  initial begin
    store#(3)::fill(1000);
    store#(5)::fill(1000);
    store#(3)::fill(10);
    $display("T|totals %0d %0d", store#(3)::total, store#(5)::total);
    for (int i = 0; i < 500; i++) begin
      a.q.push_back(1);
      b.q.push_back(2);
    end
    fork
      a.run(400);
      b.run(400);
    join
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "fill W=3 sum=3000 total=3000",
            "fill W=5 sum=5000 total=5000",
            "fill W=3 sum=30 total=3030",
            "totals 3030 5000",
            "run id=901",
            "run id=1402",
        ]
    );
}

/// §16.4.2: a deferred assertion's report matures once, after its process has
/// waited or ended. A long loop is no such point.
#[test]
fn a_deferred_report_is_neither_dropped_nor_early() {
    let got = lines(
        r#"
module top;
  int reports, early;
  bit busy;
  task automatic never(int i);
    if (i < 0) #1;
  endtask
  function void note();
    reports++;
    if (busy) early++;
  endfunction
  initial begin
    #1 busy = 1;
    a1: assert #0 (reports > 0) else note();
    for (int i = 0; i < 1000; i++) never(i);
    busy = 0;
    #1 $display("T|reports %0d, early %0d", reports, early);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(got, ["reports 1, early 0"]);
}

/// A loop that polls a flag and never waits may keep the others from running
/// forever (§4.7). Once the stall check has found no progress, the processes
/// queued for this time run before any time passes, and the loop sees the flag.
#[test]
fn a_polling_loop_sees_the_flag_after_the_stall_check() {
    let (ok, text) = run_with_stall_limit(
        "poll",
        r#"
module top;
  bit flag;
  int x;
  initial begin
    #1;
    forever begin
      wait (x == 0);
      if (flag) break;
    end
    $display("T|polled the flag at %0t", $time);
  end
  initial begin
    #1 flag = 1;
    #9 $display("T|end at %0t", $time);
  end
endmodule
"#,
        None,
    );
    assert!(ok, "{text}");
    assert!(
        text.contains("T|polled the flag at 1\nT|end at 10\n"),
        "{text}"
    );
    assert!(!text.contains("STALLED"), "{text}");
}

/// A loop that never waits and never ends is still reported with its source.
#[test]
fn an_endless_loop_is_still_reported() {
    let src = r#"
module top;
  int x;
  initial begin
    #1;
    while (1) if (x < 0) #1;
  end
  initial begin
    #1 $display("T|the other process ran at %0t", $time);
    #10 $display("T|and later at %0t", $time);
  end
endmodule
"#;
    let forever = src.replace(
        "while (1) if (x < 0) #1;",
        "forever begin wait (x == 0); end",
    );
    assert_ne!(src, forever);
    for (name, src) in [("endless", src), ("endless_forever", &forever)] {
        let (ok, text) = run_with_stall_limit(name, src, Some("2000"));
        assert!(!ok, "{text}");
        assert!(text.contains("STALLED"), "{text}");
        assert!(text.contains("process 0 — initial block at"), "{text}");
        assert!(text.contains("T|the other process ran at 1\n"), "{text}");
    }
}
