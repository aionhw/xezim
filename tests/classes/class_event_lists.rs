//! IEEE 1800-2023 §9.4.2, §15.5: an event control with a list of terms resumes
//! when any one of them occurs, a class event as well as a declared event, a
//! signal, a clock edge or a class variable, and it resumes once.

fn lines(decls: &str, body: &str) -> Vec<String> {
    let src = format!(
        r#"
module top;
  class C;
    event m, k; event f[2]; static event s; int n; bit g;
    task in_method(); @(m or k); $display("R method %0t", $time); endtask
    task formal(event a); @(a or m); $display("R formal %0t", $time); endtask
    task by_ref(ref event a); @(a or m); $display("R ref %0t", $time); endtask
    task local_event();
      event l;
      fork
        begin @(l or m); $display("R local %0t", $time); end
        #1 ->l;
      join
    endtask
  endclass
  C c = new, d = new; event e, e2; bit clk, x; int v;
  {decls}
  initial begin
    #1;
    {body}
    $finish;
  end
endmodule
"#
    );
    let sim = xezim::simulate(&src, 1000).expect("simulate");
    sim.output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|line| line.starts_with("R "))
        .collect()
}

/// `@(list)` in a process, with triggers after it. Time starts at 1.
fn wait_for(list: &str, triggers: &str) -> Vec<String> {
    lines(
        "",
        &format!(r#"fork begin @({list}); $display("R %0t", $time); end {triggers} join"#),
    )
}

#[test]
fn any_term_of_a_list_with_a_class_event_wakes_the_process() {
    for (list, triggers, want) in [
        ("c.m or e", "#1 ->c.m; #2 ->e;", "R 2"),
        ("c.m or e", "#2 ->c.m; #1 ->e;", "R 2"),
        ("e, c.m", "#1 ->c.m;", "R 2"),
        ("c.m or x", "#1 ->c.m; #2 x = 1;", "R 2"),
        ("c.m or x", "#2 ->c.m; #1 x = 1;", "R 2"),
        ("posedge clk or c.m", "#1 ->c.m; #2 clk = 1;", "R 2"),
        ("negedge clk or c.m", "#1 clk = 1; #2 ->c.m;", "R 3"),
        ("c.m or d.m or e", "#1 ->d.m;", "R 2"),
        ("c.m or (v + 1)", "#1 v = 1;", "R 2"),
        ("C::s or e", "#1 ->C::s;", "R 2"),
        ("c.f[1] or e", "#1 ->c.f[0]; #2 ->c.f[1];", "R 3"),
        ("c.m or e", "#1 ->>c.m;", "R 2"),
    ] {
        assert_eq!(wait_for(list, triggers), [want], "@({list}) with {triggers}");
    }
}

/// A class variable has no signal; the list waits for its change.
#[test]
fn a_list_mixes_events_and_class_variables() {
    for (list, triggers, want) in [
        ("c.m or c.n", "#1 ->c.m; #2 c.n = 4;", "R 2"),
        ("c.m or c.n", "#2 ->c.m; #1 c.n = 4;", "R 2"),
        ("c.m or c.n or x", "#2 ->c.m; #1 x = 1;", "R 2"),
        ("e or c.n", "#1 ->e;", "R 2"),
        ("e or c.n", "#1 c.n = 4;", "R 2"),
    ] {
        assert_eq!(wait_for(list, triggers), [want], "@({list}) with {triggers}");
    }
}

/// §9.4.2.3: a trigger while the guard is false does not end the wait.
#[test]
fn a_guard_applies_to_its_own_term() {
    for (list, triggers, want) in [
        ("c.m iff c.g or e", "#1 ->c.m; #2 ->e;", "R 3"),
        ("c.m iff c.g or e", "begin #1 c.g = 1; #1 ->c.m; end", "R 3"),
        ("c.m iff x or e", "begin #1 ->c.m; #1 x = 1; #1 ->c.m; end", "R 4"),
        ("c.m or e iff x", "#1 ->e; #2 ->c.m;", "R 3"),
    ] {
        assert_eq!(wait_for(list, triggers), [want], "@({list}) with {triggers}");
    }
}

/// §15.5.5: a term refers to the event the variable holds.
#[test]
fn a_list_follows_merged_and_null_events() {
    for (setup, trigger) in [("c.m = e2;", "e2"), ("c.m = d.m;", "d.m"), ("c.m = null;", "e")] {
        let body = format!(
            r#"{setup} fork begin @(c.m or e); $display("R %0t", $time); end #1 ->{trigger}; join"#
        );
        assert_eq!(lines("", &body), ["R 2"], "{setup}");
    }
}

/// The terms that did not occur leave nothing behind: neither a second resume
/// nor a wake-up of a later wait of the process.
#[test]
fn the_process_resumes_once() {
    let body = r#"
    fork
      begin
        @(c.m or c.n or x or e); $display("R first %0t", $time);
        @(c.k); $display("R second %0t", $time);
      end
      begin
        #1 begin ->e; ->c.m; x = 1; c.n = 1; end
        #1 ->c.m; #1 ->e; #1 c.n = 2; #1 x = 0; #1 ->c.k;
      end
    join
    fork
      begin fork @(c.m or c.n or x) $display("R killed"); join_none #1 disable fork; end
      #2 ->c.m; #3 c.n = 9; #4 x = 1;
    join
    fork
      begin repeat (3) @(c.m or e); $display("R repeat %0t", $time); end
      begin #1 ->c.m; #1 ->e; #1 ->c.m; end
    join
    v <= @(c.m or e) 9;
    #1 ->c.m; #1 $display("R nonblocking %0d", v);
    v = 1; ->e; #1 $display("R nonblocking %0d", v);
"#;
    assert_eq!(
        lines("", body),
        [
            "R first 2",
            "R second 7",
            "R repeat 14",
            "R nonblocking 9",
            "R nonblocking 1",
        ]
    );
}

#[test]
fn lists_in_always_blocks_and_methods() {
    let decls = r#"
  always @(c.m or posedge clk) $display("R clock %0t", $time);
  always @(c.k or c.n) $display("R value %0t", $time);
"#;
    let body = r#"
    ->c.m; #1 clk = 1; #1 clk = 0; #1 ->c.m;
    #1 ->c.k; #1 c.n = 2; #1 ->c.k;
"#;
    assert_eq!(
        lines(decls, &format!("{body} #1;")),
        [
            "R clock 1", "R clock 2", "R clock 4", "R value 5", "R value 6", "R value 7",
        ]
    );
    let body = r#"
    fork d.in_method(); #1 ->d.k; join
    fork d.formal(e); #1 ->e; join
    fork d.formal(e); #1 ->d.m; join
    fork d.by_ref(e); #1 ->d.m; join
    d.local_event();
"#;
    assert_eq!(
        lines("", body),
        ["R method 2", "R formal 3", "R formal 4", "R ref 5", "R local 6"]
    );
}
