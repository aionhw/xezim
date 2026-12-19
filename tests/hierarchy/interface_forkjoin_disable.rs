//! IEEE 1800-2023 §25.7.4: a `disable` of an `extern forkjoin` task stops
//! every module's call when the task is named through the interface
//! instance, and only that module's call when it is named through the
//! module instance.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect()
}

fn workers(disable: &str) -> String {
    format!(
        r#"
interface bus;
  extern forkjoin task work(input int d);
  modport tgt(export work);
endinterface
module w #(int id = 0) (bus.tgt a);
  task a.work(input int d);
    #(d * id);
    $display("R done %0d t=%0t", id, $time);
  endtask
endmodule
module top;
  bus b();
  w #(1) u1(b);
  w #(2) u2(b);
  initial begin
    fork b.work(10); join_none
    #5 disable {disable};
    #30 $display("R end t=%0t", $time);
  end
endmodule
"#
    )
}

#[test]
fn disabling_through_the_interface_stops_every_call() {
    assert_eq!(lines(&workers("b.work")), ["R end t=35"]);
}

#[test]
fn disabling_through_a_module_instance_stops_only_its_call() {
    assert_eq!(
        lines(&workers("u1.a.work")),
        ["R done 2 t=20", "R end t=35"]
    );
}

#[test]
fn disabling_a_task_of_another_module_instance_stops_it() {
    // §9.6.2: `disable u.t` from another module names the task by its
    // instance path; only the task's last name was looked up, so the
    // running call was not found.
    let out = lines(
        r#"
module m;
  task t(input int d);
    #d;
    $display("R done t=%0t", $time);
  endtask
endmodule
module top;
  m u();
  initial begin
    fork begin
      u.t(10);
      $display("R returned t=%0t", $time);
    end join_none
    #5 disable u.t;
    #30 $display("R end t=%0t", $time);
  end
endmodule
"#,
    );
    assert_eq!(out, ["R returned t=5", "R end t=35"]);
}

/// §9.6.2: a qualified disable must pass through a nested task with
/// the same leaf name before resuming the caller of the selected task.
#[test]
fn disabling_qualified_task_passes_a_same_named_nested_task() {
    let out = lines(
        r#"
module inner_worker;
  task t;
    #20 $display("R inner done");
  endtask
endmodule
module worker;
  inner_worker child();
  task t;
    child.t();
    $display("R outer done");
  endtask
endmodule
module top;
  worker u();
  initial begin
    fork begin
      u.t();
      $display("R caller t=%0t", $time);
    end join_none
    #5 disable u.t;
    #25 $display("R end t=%0t", $time);
  end
endmodule
"#,
    );
    assert_eq!(out, ["R caller t=5", "R end t=30"]);
}
