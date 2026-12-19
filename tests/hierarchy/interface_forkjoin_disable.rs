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

/// §9.6.2: disabling a task terminates its children; forks from the
/// caller survive, including a grandchild adopted during the task.
#[test]
fn disabling_qualified_task_preserves_callers_forks() {
    let out = lines(
        r#"
module worker;
  task t;
    fork
      #20 $display("R task child");
      begin
        #1;
        fork #22 $display("R adopted task child"); join_none
      end
    join_none
    #25 $display("R task done");
  endtask
endmodule
module top;
  worker u();
  initial begin
    fork
      #15 $display("R caller child t=%0t", $time);
      begin
        #1;
        fork #15 $display("R adopted caller child t=%0t", $time); join_none
      end
    join_none
    u.t();
    $display("R caller resumed t=%0t", $time);
  end
  initial begin
    #5 disable u.t;
    #30 $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["R caller resumed t=5", "R caller child t=15", "R adopted caller child t=16"]);
}

/// §9.6.2: a task disabling itself still owns the forks it started.
#[test]
fn disabling_own_task_stops_only_its_forks() {
    let out = lines(
        r#"
task t;
  fork #10 $display("R task child"); join_none
  #2 disable t;
endtask
module top;
  initial begin
    fork #8 $display("R caller child t=%0t", $time); join_none
    t();
    $display("R caller resumed t=%0t", $time);
    #20 $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["R caller resumed t=2", "R caller child t=8"]);
}

/// §9.6.2: returning from an inner activation leaves the outer one active.
#[test]
fn disabling_recursive_task_finds_outer_activation() {
    let out = lines(
        r#"
task automatic t(input int depth);
  if (depth == 0) #1;
  else begin
    t(depth - 1);
    #20 $display("R outer task done");
  end
endtask
module top;
  initial fork begin
    t(1);
    $display("R caller resumed t=%0t", $time);
  end join_none
  initial begin
    #5 disable t;
    #25 $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["R caller resumed t=5"]);
}

/// §9.6.2: a fork child can disable its ancestor's qualified task.
#[test]
fn task_child_can_disable_the_qualified_task_it_came_from() {
    let out = lines(
        r#"
module worker;
  task t;
    fork begin
      #5 disable top.u.t;
      $display("R disabling child survived");
    end join
    $display("R task returned normally");
  endtask
endmodule
module top;
  worker u();
  initial begin
    fork #15 $display("R caller child t=%0t", $time); join_none
    u.t();
    $display("R caller resumed t=%0t", $time);
    #30 $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["R caller resumed t=5", "R caller child t=15"]);
}
