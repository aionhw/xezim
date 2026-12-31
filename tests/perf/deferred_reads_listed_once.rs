//! §10.3, §4.4: a blocking write by a process defers the continuous
//! assignments it triggers until the process yields, by listing the signals
//! they read. An assignment with a read xezim cannot resolve (here a queue
//! that its function writes) is triggered by every later write too, and all
//! its reads were visited again each time, although they were listed
//! already: the cost of one write grew with the number of signals the
//! assignment reads. The deterministic work counter `deferred_read_visits`
//! must not grow with the number of writes.

/// `sum` reads `signals` variables and is triggered by every write.
fn design(signals: usize, writes: usize) -> String {
    let decls: String = (0..signals).map(|i| format!("  int r{i} = 0;\n")).collect();
    let adds: String = (0..signals).map(|i| format!("    s += r{i};\n")).collect();
    let last = signals - 1;
    format!(
        r#"
module top;
  bit go = 0, done = 0;
  logic [7:0] sel;
  wire [7:0] sel_next = sel + 8'd1;
  int log_q[$];
{decls}
  function automatic int sum(bit changed);
    int s = 0;
    if (!changed) return 0;
    log_q.push_back(1);
{adds}
    return s;
  endfunction
  int e;
  assign e = sum(go !== done);
  class item_t;
    int id;
    item_t link;
  endclass
  item_t head, it;
  int made;
  initial begin
    sel = 8'd1;
    for (int i = 0; i < {writes}; i++) begin
      it = new;
      it.id = i;
      it.link = head;
      head = it;
      made++;
    end
    $display("T|built %0d sel_next=%0d", made, sel_next);
    #1;
    go = 1;
    for (int step = 1; step <= 4; step++) begin
      r{last} = step;
      it = new;
      r0 = 10 * step;
      sel = 8'(step);
      $display("T|write %0d sel_next=%0d e=%0d", step, sel_next, e);
      #1;
      $display("T|yield %0d sel_next=%0d e=%0d", step, sel_next, e);
    end
    $finish;
  end
endmodule
"#
    )
}

fn run(signals: usize, writes: usize) -> (Vec<String>, u64) {
    let sim = xezim::simulate(&design(signals, writes), 100).expect("simulate the design");
    let lines = (sim.output.iter())
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("T|"))
        .collect();
    (lines, sim.deferred_read_visits())
}

#[test]
fn deferred_read_visits_do_not_grow_with_the_writes() {
    let (_, few) = run(200, 100);
    let (lines, many) = run(200, 2000);
    assert_eq!(lines[0], "T|built 2000 sel_next=x");
    // The reads are listed, so the design does take the deferring path.
    assert!(
        few >= 200,
        "the reads of `sum` were not deferred: {few} visits"
    );
    assert_eq!(
        few, many,
        "each blocking write visited the listed reads again"
    );
}

/// The list is emptied each time the process yields; the writes after that
/// must list the reads again, or `e` and `sel_next` keep an old value.
#[test]
fn reads_are_listed_again_after_each_yield() {
    let (lines, _) = run(20, 50);
    assert_eq!(
        lines,
        [
            "T|built 50 sel_next=x",
            "T|write 1 sel_next=2 e=0",
            "T|yield 1 sel_next=2 e=11",
            "T|write 2 sel_next=2 e=11",
            "T|yield 2 sel_next=3 e=22",
            "T|write 3 sel_next=3 e=22",
            "T|yield 3 sel_next=4 e=33",
            "T|write 4 sel_next=4 e=33",
            "T|yield 4 sel_next=5 e=44",
        ]
    );
}
