//! IEEE 1800-2017 §16.9.3: `$rose`, `$fell`, `$stable`, `$changed` and `$past`
//! compare the value sampled now with the one sampled at the latest earlier
//! time step of their clocking event. An event with a guard, a list, an edge
//! of a select or an expression, and a clocking block were dropped, so nothing
//! had changed. A call in a declaration, an immediate assertion or a loop
//! condition had no clocking event at all.

/// The lines starting with `T|` that `src` prints.
fn t_lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    (sim.output.iter())
        .filter_map(|o| o.message.strip_prefix("T|"))
        .map(|l| l.trim_end().to_string())
        .collect()
}

const EVENTS: [&str; 17] = [
    "@(posedge ack)",
    "@(negedge ack)",
    "@(edge ack)",
    "@(ack)",
    "@ack",
    "@(posedge v[1])",
    "@(v)",
    "@(posedge ps.c)",
    "@(posedge (ack))",
    "@(posedge (ack && en))",
    "@(posedge ack iff en)",
    "@(posedge clk iff en)",
    "@(posedge ack or posedge en)",
    "@(posedge ack, negedge en)",
    "@(posedge i.c)",
    "@(cb)",
    "@(ev)",
];

/// The calls made by `process` agree with a model of the sampled values,
/// which counts what differs in `bad`.
fn check(process: &str) {
    for event in EVENTS {
        let process = process.replace(
            "CALLS",
            "r = $rose(k, EV); f = $fell(k, EV); s = $stable(k, EV); c = $changed(k, EV); \
             p = $past(k, 1, , EV);",
        );
        let src = format!(
            r#"`timescale 1ns/1ns
module inst(input c); endmodule
module top;
  bit clk; logic ack = 0, en = 1; logic [3:0] v = 0, k = 2, held = 2, last = 2, prior = 2; event ev;
  struct packed {{logic a; logic c;}} ps = 0; inst i(ack);
  always #5 clk = !clk; always #17 ack = !ack; always #41 en = !en; always #13 v++;
  always #19 ps.c = !ps.c; always #27 -> ev; always #12 k = {{k[2:0], k[3] ^ k[2]}};
  clocking cb @(posedge ack); endclocking
  longint at = -1; int bad = 0, n = 0; logic r, f, s, c; logic [3:0] p;
  always #1 held <= k;
  always {event} begin if (at != $time) prior = last; at = $time; last = held; end
  task check; automatic logic [3:0] was = at == $time ? prior : last;
    n++; bad += r !== (held[0] && !was[0]) || f !== (!held[0] && was[0]);
    bad += s !== (held === was) || c !== (held !== was) || p !== was; endtask
  {process}
  initial #301 begin $display("T|%0d %0d", n > 8, bad); $finish; end
endmodule
"#,
            process = process.replace("EV", event)
        );
        assert_eq!(t_lines(&src), ["1 0"], "{src}");
    }
}

#[test]
fn an_event_of_its_own_in_an_always_block() {
    check("always @(posedge clk) begin CALLS #0 #0 check(); end");
    check(
        "always @(posedge clk) begin CALLS end always @(negedge clk) #0;  always @(posedge clk) #0 #0 check();",
    );
}

#[test]
fn an_event_of_its_own_in_an_initial_block() {
    check("initial forever begin @(posedge clk); CALLS #0 #0 check(); end");
    check("initial forever begin #6; CALLS #0 #0 check(); end");
}

/// Each place in a statement that evaluates an expression samples `k` by the
/// clock of the block: `k` rises at 4 of the clock's edges.
#[test]
fn a_call_in_any_expression_of_a_statement() {
    let src = r#"`timescale 1ns/1ns
module top;
  bit clk; always #5 clk = !clk; logic k = 0; always #20 k = !k; int n[8];
  function automatic logic id(logic x); return x; endfunction
  always @(posedge clk) begin
    automatic logic r = $rose(k);
    n[0] += r;
    if (id($rose(k))) n[1]++;
    assert (!$rose(k)) else n[2]++;
    for (int i = $rose(k); i > 0; i--) n[3]++;
    for (int i = 0; i < 1 && $rose(k); i++) n[4]++;
    repeat ($rose(k)) n[5]++;
    while ($rose(k)) begin n[6]++; break; end
    case (1'b1) $rose(k): n[7]++; default: ; endcase
  end
  initial #161 begin $display("T|%p", n); $finish; end
endmodule
"#;
    assert_eq!(t_lines(src), ["'{4, 4, 4, 4, 4, 4, 4, 4}"]);
}

/// A process with a wait in its body samples by its own clock too.
#[test]
fn a_call_in_a_declaration_of_a_block_that_waits() {
    let src = r#"`timescale 1ns/1ns
module top;
  bit clk; always #5 clk = !clk; logic k = 1, a = 0; logic [1:0] p; int n = 0;
  always @(posedge clk) begin
    automatic logic r = $changed(k); automatic logic q = $past(k, 1, , @(posedge a));
    p = {r, q}; #1 n++;
  end
  initial #22 k = 0; initial #21 $display("T|%b", p); initial #27 begin $display("T|%b", p); $finish; end
endmodule
"#;
    assert_eq!(t_lines(src), ["01", "11"]);
}

/// §14.13: `default clocking` supplies its own event, whatever its edge.
#[test]
fn the_default_clockings_edge() {
    let src = r#"`timescale 1ns/1ns
module top;
  bit clk; always #5 clk = !clk; logic k = 0; initial #12 k = 1;
  default clocking cb @(negedge clk); endclocking
  initial begin #13 $display("T|%b", $rose(k)); #4 $display("T|%b", $rose(k)); #5 $display("T|%b", $rose(k)); $finish; end
endmodule
"#;
    assert_eq!(t_lines(src), ["1", "1", "0"]);
}

/// §14.14, §16.9.4: `$global_clock` is the event of the global clocking,
/// with its guard and every term.
#[test]
fn a_global_clocking_with_any_event() {
    for (event, guarded) in [
        ("posedge clk iff en", "posedge clk iff en && a"),
        (
            "posedge clk or negedge c2",
            "posedge clk iff a or negedge c2 iff a",
        ),
        ("negedge s.y", "negedge s.y iff a"),
        ("clk", "clk iff a"),
    ] {
        let src = format!(
            r#"`timescale 1ns/1ns
module top;
  bit clk, c2; logic en = 0, a = 0; int n[4], m[4]; struct packed {{bit x; bit y;}} s;
  always #5 clk = !clk; always #7 c2 = !c2; always #13 en = !en; always #17 a = !a;
  assign s = {{1'b0, clk}};
  global clocking gc @({event}); endclocking
  always @({event}) begin n[0]++; if ($past(a, 1, , @({event}))) n[1]++; end
  always @($global_clock) begin m[0]++; if ($past_gclk(a)) m[1]++; end
  always @({guarded}) n[2]++;
  always @($global_clock iff a) m[2]++;
  cover property (@({event}) a) n[3]++;
  cover property (@($global_clock) a) m[3]++;
  initial #300 begin
    $display("T|%0d %0d %0d %0d %0d", n[0] > 9, n[0] == m[0], n[1] == m[1], n[2] == m[2], n[3] == m[3]);
    $finish;
  end
endmodule
"#
        );
        assert_eq!(t_lines(&src), ["1 1 1 1 1"], "{src}");
    }
}
