//! IEEE 1800-2017 §9.4.3, §15.3, §4.7: a `wait (cond)` made true by a write
//! resumes before the process that a later `semaphore.put()` of the same
//! process hands the key to. The getter reset the condition first and the
//! waiter never resumed. UVM's sequencer relies on this order (`item_done`
//! sets the id, then the driver's `pipeline_lock.put()`).

#[test]
fn wait_woken_before_semaphore_put_resumes_before_the_getter() {
    let src = r#"
class spw_sqr;
  int flag = -1;
  task waiter(string n, int id);
    flag = -1;
    wait (flag == id);
    $display("SPW [%0t] %s resumed", $time, n);
  endtask
endclass
module spw;
  spw_sqr s = new();
  semaphore sem = new(0);
  initial s.waiter("A", 7);
  initial begin
    #10 s.flag = 7;
    sem.put();
  end
  initial begin
    sem.get();
    s.waiter("C", 4);
  end
  initial #100 $finish;
endmodule
"#;
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(lines.contains(&"SPW [10] A resumed"), "{lines:?}");
}
