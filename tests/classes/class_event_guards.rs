//! IEEE 1800-2023 §9.4.2.3, §15.5: `@(c.m iff g)` on a class event. The guard
//! is evaluated when the event is triggered, in the scope of the process that
//! waits, and a trigger while it is false leaves the process waiting.

fn lines(decls: &str, body: &str) -> String {
    let src = format!(
        r#"
package pk;
  class C;
    event m; static event s; static bit sg; bit g; int x;
    task fire(); ->m; endtask
    task own(); @(m iff g); $display("R own %0t", $time); endtask
    task arg(int limit); @(m iff x > limit); $display("R arg %0t", $time); endtask
    task by_ref(ref bit r); @(m iff r); $display("R ref %0t", $time); endtask
    static task on_static(); @(s iff sg); $display("R static %0t", $time); endtask
  endclass
endpackage
module sub;
  bit g;
  task fire(pk::C k); ->k.m; endtask
  task automatic waits(pk::C k); @(k.m iff g); $display("R sub %0t", $time); endtask
endmodule
module top;
  import pk::*;
  C c = new, d = new; event e; bit clk, g, gg; logic lx; int v, calls;
  sub u();
  function bit counted(); calls++; return g; endfunction
  {decls}
  initial begin
    #1;
    {body}
    #1 $display("R END");
    $finish;
  end
endmodule
"#
    );
    let sim = xezim::simulate(&src, 1000).expect("simulate");
    let lines: Vec<String> = sim
        .output
        .iter()
        .filter_map(|o| o.message.trim().strip_prefix("R ").map(str::to_string))
        .collect();
    lines.join(" ").strip_suffix("END").expect("the test ends").trim().to_string()
}

/// The times at which `always @(control)` runs.
fn times(control: &str, body: &str) -> String {
    lines(&format!(r#"always @({control}) $display("R %0t", $time);"#), body)
}

/// Triggers with the guard false, true and false, at 2, 4 and 6.
const TOGGLE: &str = "#1 ->c.m; #1 g = 1; #1 ->c.m; #1 g = 0; #1 ->c.m;";

#[test]
fn the_guard_is_read_when_the_event_is_triggered() {
    for (control, body, want) in [
        ("c.m iff g", TOGGLE, "4"),
        ("c.m iff g", "#1 ->c.m; g = 1; #1 ->c.m;", "3"),
        ("c.m iff g", "g = 1; #1 ->c.m; g = 0; #1 ->c.m;", "2"),
        ("c.m iff lx", "#1 ->c.m; #1 lx = 1; #1 ->c.m; lx = 1'bz; #1 ->c.m;", "4"),
        ("c.m iff v", "#1 ->c.m; #1 v = 2; #1 ->c.m;", "4"),
        ("c.m iff c.g", "#1 ->c.m; #1 c.g = 1; #1 ->c.m;", "4"),
        ("C::s iff g", "#1 ->C::s; #1 g = 1; #1 ->C::s;", "4"),
    ] {
        assert_eq!(times(control, body), want, "@({control}): {body}");
    }
    // Once for each trigger.
    let body = format!(r#"{TOGGLE} $display("R calls %0d", calls);"#);
    assert_eq!(times("c.m iff counted()", &body), "4 calls 3");
}

#[test]
fn the_guard_is_read_in_the_scope_of_the_waiting_process() {
    for (decls, body, want) in [
        // The object and the instance that trigger have a `g` of their own.
        (
            r#"always @(c.m iff g) $display("R %0t", $time);"#,
            "c.g = 1; #1 c.fire(); #1 g = 1; c.g = 0; #1 c.fire();",
            "4",
        ),
        (
            r#"always @(c.m iff g) $display("R %0t", $time);"#,
            "u.g = 1; #1 u.fire(c); #1 g = 1; u.g = 0; #1 u.fire(c);",
            "4",
        ),
        ("initial u.waits(c);", "#1 g = 1; ->c.m; #1 g = 0; u.g = 1; ->c.m;", "sub 3"),
        ("initial c.own();", "#1 g = 1; c.fire(); #1 c.g = 1; #1 c.fire();", "own 4"),
        ("initial c.arg(3);", "#1 ->c.m; #1 c.x = 4; #1 ->c.m;", "arg 4"),
        ("initial c.by_ref(gg);", "#1 ->c.m; #1 gg = 1; #1 ->c.m;", "ref 4"),
        ("initial C::on_static();", "#1 ->C::s; #1 C::sg = 1; #1 ->C::s;", "static 4"),
    ] {
        assert_eq!(lines(decls, body), want, "{decls} {body}");
    }
}

#[test]
fn repeated_and_intra_assignment_waits_count_only_accepted_triggers() {
    let show = r#"$display("R %0t", $time);"#;
    let twice = format!("{TOGGLE} #1 g = 1; #1 ->c.m;");
    for (process, body, want) in [
        (format!("initial begin repeat (2) @(c.m iff g); {show} end"), &*twice, "8"),
        (format!("initial begin v = @(c.m iff g) 5; {show} end"), TOGGLE, "4"),
        (format!("initial begin v = repeat (2) @(c.m iff g) 5; {show} end"), &*twice, "8"),
        (format!("initial v <= @(c.m iff g) 5; always @(v) {show}"), TOGGLE, "4"),
    ] {
        assert_eq!(lines(&process, body), want, "{process}");
    }
}

#[test]
fn a_list_keeps_waiting_when_a_guard_is_false() {
    for (list, body, want) in [
        ("c.m iff g or e", "#1 ->c.m; g = 1; #1 ->c.m; g = 0; #1 ->c.m; #1 ->e;", "3 5"),
        ("c.m iff g or d.m iff gg", "#1 ->c.m; ->d.m; #1 gg = 1; ->d.m; #1 g = 1; ->c.m;", "3 4"),
        ("C::s iff g or e", "#1 ->C::s; #1 g = 1; ->C::s; #1 ->e;", "3 4"),
        // One event in two terms ends the wait once.
        ("c.m iff g or c.m", "#1 ->c.m; #1 g = 1; #1 ->c.m;", "2 4"),
    ] {
        assert_eq!(times(list, body), want, "@({list}): {body}");
    }
}
