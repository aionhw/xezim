//! IEEE 1800-2023 §8.4, §9.4.2, §15.5: a class event waited for through a null
//! handle. There is no event to wait for until the handle refers to an object,
//! so the process stays blocked until then, and waits for that object's event
//! after it.

fn lines(decls: &str, body: &str) -> Vec<String> {
    let src = format!(
        r#"
module top;
  typedef event ev_t;
  class C;
    event m; static event s; C next; int x; bit g;
    task in_method(); forever begin @(next.m); $display("R %0t", $time); guard(); end endtask
    task in_list(); @(next.m or m); $display("R %0t", $time); endtask
    function void guard(); if ($time == 0) $finish; endfunction
  endclass
  class E extends C; endclass
  class P #(type T = int); T m; endclass
  class PE extends P #(event); endclass
  C c, d, a[], f[2], q[$]; E derived; P #(ev_t) p; P #(int) value; PE base;
  event e; bit clk, g; int v;
  {decls}
  initial begin
    #1;
    {body}
    #1 $display("END");
    $finish;
  end
endmodule
"#
    );
    let sim = xezim::simulate(&src, 1000).expect("simulate");
    sim.output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|line| line.starts_with("R ") || line == "END")
        .collect()
}

/// The times at which `always @(control)` runs, ended by the end of the test.
/// The block stops the simulation when it runs at time 0.
fn times(control: &str, body: &str) -> String {
    let decls = format!(
        r#"always @({control}) begin $display("R %0t", $time); if ($time == 0) $finish; end"#
    );
    lines(&decls, body).join(" ").replace("R ", "")
}

#[test]
fn an_always_block_waits_for_the_object_and_then_for_its_event() {
    for (control, body, want) in [
        ("c.m", "#1 c = new; #1 ->c.m; #1 ->c.m;", "3 4 END"),
        ("(c.m)", "#1 c = new; #1 ->c.m;", "3 END"),
        ("derived.m", "#1 derived = new; #1 ->derived.m;", "3 END"),
        ("a[1].m", "#1 a = new[2]; a[1] = new; #1 ->a[1].m;", "3 END"),
        ("f[1].m", "#1 f[1] = new; #1 ->f[1].m;", "3 END"),
        ("q[0].m", "#1 begin C n; n = new; q.push_back(n); end #1 ->q[0].m;", "3 END"),
        ("c.m iff g", "#1 c = new; #1 ->c.m; #1 g = 1; #1 ->c.m;", "5 END"),
        ("c.m", "#1 c = new; #1 ->c.m; c = null; #1 c = new; #1 ->c.m;", "3 5 END"),
        ("c.m", "#3;", "END"),
    ] {
        assert_eq!(times(control, body), want, "@({control}): {body}");
    }
}

#[test]
fn a_type_parameter_bound_to_event_is_waited_for_like_an_event() {
    for (control, body, want) in [
        ("p.m", "#1 p = new; #1 ->p.m; #1 ->p.m;", "3 4 END"),
        ("base.m", "#1 base = new; #1 ->base.m;", "3 END"),
        // Another specialization's member is a value.
        ("value.m", "#1 value = new; #1 value.m = 4;", "2 3 END"),
    ] {
        assert_eq!(times(control, body), want, "@({control}): {body}");
    }
}

#[test]
fn every_kind_of_wait_blocks_on_a_null_handle() {
    let make = "#1 c = new; #1 ->c.m; #1 ->c.m;";
    let show = r#"$display("R %0t", $time);"#;
    for (process, want) in [
        (format!("initial begin @(c.m); {show} end"), "R 3"),
        (format!("initial begin @c.m; {show} end"), "R 3"),
        (format!("initial begin repeat (2) @(c.m); {show} end"), "R 4"),
        (format!("initial begin v = @(c.m) 5; {show} end"), "R 3"),
        (format!("initial begin v = repeat (2) @(c.m) 5; {show} end"), "R 4"),
        (format!("initial begin v <= repeat (2) @(c.m) 5; @(v) {show} end"), "R 4"),
        (format!("initial begin @(c.m) begin #1; {show} end end"), "R 4"),
        (
            format!("initial begin fork begin @(c.m); {show} end join_none #1 disable fork; end"),
            "",
        ),
    ] {
        let got = lines(&process, make).join(" ");
        assert_eq!(got, format!("{want} END").trim(), "{process}");
    }
}

#[test]
fn a_method_waits_through_a_null_property() {
    let body = "c = new; fork c.in_method(); join_none #2 c.next = new; #1 ->c.next.m; #1 ->c.next.m;";
    assert_eq!(lines("", body), ["R 4", "R 5", "END"]);
    let body = "c = new; fork c.in_list(); join_none #2 c.next = new; #1 ->c.next.m;";
    assert_eq!(lines("", body), ["R 4", "END"]);
    let body = "c = new; fork c.in_list(); join_none #2 c.next = new; #1 ->c.m;";
    assert_eq!(lines("", body), ["R 4", "END"]);
}

#[test]
fn an_event_list_picks_up_the_object_of_a_null_handle() {
    for (list, body, want) in [
        ("c.m or e", "#1 ->e; #1 c = new; #1 ->c.m; #1 ->e;", "2 4 5 END"),
        ("posedge clk or c.m", "#1 clk = 1; #1 c = new; #1 ->c.m;", "2 4 END"),
        ("c.m or d.m", "#1 c = new; #1 ->c.m; #1 d = new; #1 ->d.m; #1 ->c.m;", "3 5 6 END"),
        ("c.m or c.x", "#1 c = new; #1 ->c.m; #1 c.x = 2;", "2 3 4 END"),
        // A term that occurs in the step that sets the handle counts.
        ("c.m or v", "#1 c = new; v = 5; #1 ->c.m;", "2 3 END"),
        ("c.m or e", "#1 c = new; ->e; #1 ->c.m;", "2 3 END"),
        ("c.m or d.m", "#3;", "END"),
    ] {
        assert_eq!(times(list, body), want, "@({list}): {body}");
    }
    // A changed class variable and an edge of one, in that same step.
    for list in ["c.m or d.x", "c.m or posedge d.g"] {
        let process = format!(r#"initial begin d = new; d.g = 0; @({list}); $display("R %0t", $time); end"#);
        let body = "#1 c = new; d.x = 5; d.g = 1; #1 ->c.m;";
        assert_eq!(lines(&process, body), ["R 2", "END"], "@({list})");
    }
}

/// §8.9: a static event has no receiver object, so a handle that names it can
/// be null, and it is the event that `C::s` names.
#[test]
fn a_static_event_is_waited_for_through_any_handle() {
    for (control, body, want) in [
        ("c.s", "#1 ->C::s; #1 c = new; #1 ->c.s;", "2 4 END"),
        ("C::s", "#1 ->c.s; #1 c = new; #1 ->c.s;", "2 4 END"),
        ("c.s or e", "#1 ->C::s; #1 ->e;", "2 3 END"),
    ] {
        assert_eq!(times(control, body), want, "@({control}): {body}");
    }
}
