//! §9.7 `process` await() through multi-segment member chains and
//! self-suspend (`me.suspend()` / `process::self().suspend()`).

use xezim::simulate;

fn t_lines(src: &str, max_time: u64) -> Vec<String> {
    let sim = simulate(src, max_time).expect("simulation failed");
    sim.output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect()
}

#[test]
fn process_await_member_chain_waits_for_completion() {
    let src = r#"
class Handle;
  process p;
endclass
class Outer;
  Handle sub;
  function new(); sub = new(); endfunction
endclass
module top;
  Handle h;
  Outer o;
  int done1 = 0, done2 = 0;
  initial begin : main
    h = new();
    o = new();
    fork : wk1
      begin h.p = process::self(); #10; done1 = 1; end
    join_none
    fork : wk2
      begin o.sub.p = process::self(); #15; done2 = 1; end
    join_none
    #1;
    $display("T|before h.p.await at %0t", $time);
    h.p.await();
    $display("T|after h.p.await at %0t done1=%0d", $time, done1);
    o.sub.p.await();
    $display("T|after o.sub.p.await at %0t done2=%0d", $time, done2);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src, 100),
        vec![
            "T|before h.p.await at 1",
            "T|after h.p.await at 10 done1=1",
            "T|after o.sub.p.await at 15 done2=1",
        ]
    );
}

#[test]
fn process_self_suspend_and_resume_semantics() {
    let src = r#"
module top;
  process me;
  int self_step = 1;
  initial begin
    me = process::self();
    me.suspend();
    self_step = 2;
    $display("T|self_step=%0d status=%0d", self_step, me.status());
  end
  initial #5 $display("T|time5 status_after=%0d", me.status());
endmodule
"#;
    assert_eq!(t_lines(src, 50), vec!["T|time5 status_after=3"]);

    let src_resume = r#"
module top;
  process p2, p3;
  int s1 = 0, s2 = 0, s3 = 0;

  function void fn_susp();
    process::self().suspend();
    s1 = 1;
  endfunction

  task automatic task_susp();
    p2 = process::self();
    p2.suspend();
    s2 = 1;
  endtask

  initial begin
    fn_susp();
    $display("T|after fn_susp s1=%0d", s1);
  end

  initial begin
    task_susp();
    $display("T|after task_susp s2=%0d", s2);
  end

  initial begin
    p3 = process::self();
    if (1) begin
      p3.suspend();
      s3 = 1;
    end
    $display("T|after if_susp s3=%0d", s3);
  end

  initial begin
    #1;
    $display("T|t1 p2=%0d p3=%0d s2=%0d s3=%0d", p2.status(), p3.status(), s2, s3);
    p2.resume();
    p3.resume();
    #2;
    $display("T|t3 s2=%0d s3=%0d p2=%0d p3=%0d", s2, s3, p2.status(), p3.status());
  end
endmodule
"#;
    assert_eq!(
        t_lines(src_resume, 50),
        vec![
            "T|after fn_susp s1=1",
            "T|t1 p2=3 p3=3 s2=0 s3=0",
            "T|after task_susp s2=1",
            "T|after if_susp s3=1",
            "T|t3 s2=1 s3=1 p2=0 p3=0",
        ]
    );
}
