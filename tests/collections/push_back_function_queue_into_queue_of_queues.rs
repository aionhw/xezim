//! IEEE 1800-2017 §7.10.2.4, §13.4.1: `qq.push_back(f())` into a queue of
//! queues, where `f` returns a queue, appends a copy of the returned queue.
//! It appended an empty queue; `t = f(); qq.push_back(t)` was right.

use xezim::simulate;

#[test]
fn push_back_of_a_returned_queue_copies_its_elements() {
    let src = r#"
module top;
  typedef byte unsigned bq_t[$];
  function automatic bq_t mk(int n);
    bq_t q;
    for (int i = 0; i < n; i++) q.push_back(8'(i + 1));
    return q;
  endfunction
  function automatic bq_t mk2(int n);
    for (int i = 0; i < n; i++) mk2.push_back(8'(i + 10));
  endfunction
  bq_t qq[$];
  initial begin
    qq.push_back(mk(3));
    qq.push_back(mk2(2));
    qq.push_front(mk(1));
    $display("T|%0d %0d %0d", qq[0].size(), qq[1].size(), qq[2].size());
    $display("T|%p %p %p", qq[0], qq[1], qq[2]);
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("simulate");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    assert_eq!(lines, ["1 3 2", "'{1} '{1, 2, 3} '{10, 11}"]);
}
