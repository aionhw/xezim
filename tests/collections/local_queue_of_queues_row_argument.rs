//! IEEE 1800-2017 §13.5.1, §7.10, §12.7.3: a row of an automatic task's
//! local queue of queues passed by value (`show(lq[0])`) gives the callee a
//! copy of that row. The callee saw an empty queue (`size()` 0) while
//! `foreach` ran over the 8 bits of its element type.

use xezim::simulate;

#[test]
fn row_of_a_local_queue_of_queues_as_an_argument() {
    let src = r#"
module top;
  typedef byte unsigned bq_t[$];
  function automatic string show(bq_t q);
    int n = 0;
    foreach (q[i]) n++;
    return $sformatf("%0d %0d %0d", q.size(), n, q.size() ? q[q.size() - 1] : -1);
  endfunction
  task automatic run();
    bq_t lq[$];
    bq_t t;
    t = '{8'd1, 8'd2, 8'd3};
    lq.push_back(t);
    lq.push_back('{8'd9});
    $display("T|%s | %s", show(lq[0]), show(lq[1]));
  endtask
  initial run();
endmodule
"#;
    let sim = simulate(src, 10).expect("simulate");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    assert_eq!(lines, ["3 3 3 | 1 1 9"]);
}
