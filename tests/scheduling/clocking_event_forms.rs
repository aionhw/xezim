//! IEEE 1800-2017 §9.4.2, §14.3: a clocking block takes any event as its
//! clocking event: an edge of a select or of an expression, one with a guard,
//! a change of a value, a list and a named event. A guard and the rest of a
//! list were dropped, a change was taken for a rising edge and the other forms
//! never occurred.

/// The lines starting with `T|` that `src` prints.
fn t_lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    (sim.output.iter())
        .filter_map(|o| o.message.strip_prefix("T|"))
        .map(|l| l.trim_end().to_string())
        .collect()
}

const EVENTS: [&str; 30] = [
    "(posedge v[1])",
    "(negedge v[1])",
    "(posedge v[k])",
    "(posedge v[2:1])",
    "(posedge ps.c)",
    "(posedge us.c)",
    "(posedge arr[1])",
    "(posedge ti.v[1])",
    "(posedge (clk))",
    "(posedge (clk & en))",
    "(posedge ~clk)",
    "(posedge clk iff en)",
    "(negedge clk iff !en)",
    "(edge clk iff en)",
    "(posedge v[1] iff en)",
    "(posedge ti.clk iff ti.v[1])",
    "(clk)",
    "(v)",
    "(v[1])",
    "(ps)",
    "(clk iff en)",
    "(posedge clk or negedge clk)",
    "(posedge clk, posedge en)",
    "(posedge clk iff en or v)",
    "(ev)",
    "(ev iff en)",
    "(ev or posedge clk)",
    "(ti.ev)",
    "clk",
    "ev",
];

const DATA: &str = "logic clk = 0, en = 0; logic [3:0] v = 0; int k = 1; event ev; \
    struct packed {logic [3:0] n; logic c;} ps = 0; struct {logic c; int z;} us = '{0, 0}; \
    logic arr[2] = '{0, 0}; ti_if ti(); logic [7:0] a = 0, o = 0; \
    initial repeat (60) #5 begin clk = !clk; ti.clk = clk; end always #3 a = a + 1; \
    initial repeat (42) #7 begin v = v + 1; ti.v = v; arr[1] = v[1]; ps = {v, v[0]}; us.c = v[1]; end \
    always #23 en = !en; initial repeat (27) #11 begin -> ev; -> ti.ev; end";

const LOG: &str = "longint want[$], at[$]; logic [7:0] seen[$], past[$], held; \
    always #1 held <= a;";

/// `body` runs beside data that change at several rates, and the queue `at`
/// must hold the times of the event `@EV`, and `past` the values that `a` had
/// before each of them.
fn check(items: &str, body: &str) {
    for event in EVENTS {
        let items = items
            .replace("EV", event)
            .replace("DATA", DATA)
            .replace("LOG", LOG);
        let body = body.replace("EV", event);
        let src = format!(
            r#"`timescale 1ns/1ns
interface ti_if; logic clk = 0; logic [3:0] v = 0; event ev; endinterface
{items}
module top;
  {body}
  initial #321 $finish;
endmodule
"#,
            body = body.replace("DATA", DATA).replace("LOG", LOG)
        );
        let got = t_lines(&src);
        assert_eq!(got, ["1 1 1"], "{event}\n{src}");
    }
}

const REFERENCE: &str = "always @EV begin want.push_back($time); past.push_back(held); end \
    initial #320 $display(\"T|%0d %0d %0d\", want.size() > 2, want == at, past == seen);";

#[test]
fn every_event_clocks_a_block() {
    let block = "clocking cb @EV; input a; endclocking \
        always @(cb) begin at.push_back($time); seen.push_back(cb.a); end";
    check("", &format!("DATA LOG {block} {REFERENCE}"));
    check(
        "",
        &format!("DATA if (1) begin : g LOG {block} {REFERENCE} end"),
    );
    check(
        &format!("module sub; DATA LOG {block} {REFERENCE} endmodule"),
        "sub s();",
    );
    check(
        &format!("interface sub; DATA LOG {block} {REFERENCE} endinterface"),
        "sub s();",
    );
}

#[test]
fn every_event_clocks_drives_and_cycle_delays() {
    check(
        "",
        &format!(
            "DATA LOG default clocking cb @EV; input a; output #1 o; endclocking \
             initial forever begin ##1; seen.push_back(cb.a); cb.o <= o + 1; end \
             always @(o) at.push_back($time - 1); {REFERENCE}"
        ),
    );
}

#[test]
fn every_event_clocks_assertions() {
    check(
        "",
        &format!(
            "DATA LOG default clocking cb @EV; input a; endclocking \
             cover property (1) begin at.push_back($time); seen.push_back($sampled(a)); end \
             {REFERENCE}"
        ),
    );
}

#[test]
fn a_block_of_a_program() {
    check(
        "",
        &format!(
            "DATA LOG program p; clocking cb @EV; input a; endclocking \
             initial forever begin @(cb); at.push_back($time); seen.push_back(cb.a); end \
             endprogram {REFERENCE}"
        ),
    );
}

/// §14.4: an edge skew names an edge of the clock, not of the guarded event.
#[test]
fn an_edge_skew_beside_a_guard() {
    let src = r#"`timescale 1ns/1ns
module top;
  bit clk; always #5 clk = !clk; logic en = 0, o = 0; initial #12 en = 1;
  clocking cb @(posedge clk iff en); output negedge o; endclocking
  initial #1 cb.o <= 1;
  always @(o) $display("T|%0d", $time);
  initial #50 $finish;
endmodule
"#;
    assert_eq!(t_lines(src), ["20"]);
}

/// §6.8: a declared initial value is no event, and neither is time 0.
#[test]
fn no_event_at_time_0() {
    let src = r#"module top;
  bit clk = 1; logic [3:0] v = 3; int n, m;
  clocking c @(clk); endclocking clocking d @(v); endclocking
  always @(c) n++; always @(d) m++;
  initial begin #5 $display("T|%0d %0d", n, m); v = 4; clk = 0; #5 $display("T|%0d %0d", n, m); end
endmodule
"#;
    assert_eq!(t_lines(src), ["0 0", "1 1"]);
}

/// §4.4.2, §14.3: a block clocked by another block, by its samples or by what
/// its event drives has its event in the same time slot. A process waiting
/// for such an event ran forever.
#[test]
fn a_block_clocks_another() {
    let src = r#"`timescale 1ns/1ns
module top;
  bit clk, v; logic en = 0, a = 0; longint w1[$], w2[$], w3[$], g1[$], g2[$], g3[$], g4[$];
  always #5 clk = !clk; always #13 en = !en; always #7 a = !a;
  clocking c1 @(posedge clk iff en); input a; endclocking
  clocking c2 @(c1); endclocking
  clocking c3 @(c1.a); endclocking
  clocking c4 @(posedge c1.a); endclocking
  clocking c5 @(v); endclocking
  always @(c1) v <= !v;
  always @(posedge clk iff en) w1.push_back($time);
  always @(c1.a) w2.push_back($time); always @(posedge c1.a) w3.push_back($time);
  always @(c2) g1.push_back($time); always @(c3) g2.push_back($time);
  always @(c4) g3.push_back($time); always @(c5) g4.push_back($time);
  initial #300 begin
    $display("T|%0d %0d", w1.size() > 9, w3.size() > 2);
    $display("T|%0d %0d %0d %0d", g1 == w1, g2 == w2, g3 == w3, g4 == w1); $finish;
  end
endmodule
"#;
    assert_eq!(t_lines(src), ["1 1", "1 1 1 1"]);
}
