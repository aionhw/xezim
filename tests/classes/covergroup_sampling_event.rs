//! §19.3 sampling events of a covergroup: an `iff` on the event
//! (`@(posedge clk iff en)`) used to be ignored, so every edge sampled; and
//! a named event triggered right after a process woke on a clock edge was
//! missed by the edge scan, so `@(ev)` sampled nothing. Every expected
//! number was cross-checked against the reference simulator.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100_000).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

fn assert_line(lines: &[String], want: &str) {
    assert!(
        lines.iter().any(|l| l == want),
        "expected `{want}`, got {lines:?}"
    );
}

/// Four clock edges with `en` low and two with it high: the `iff` covergroup
/// samples twice (2 of 8 values). The named event fires twice.
#[test]
fn event_iff_guard_and_named_event() {
    let l = lines(
        r#"
module tb;
  logic clk = 0, en = 0;
  logic [2:0] n = 0;
  event done_ev;
  always #5 clk = ~clk;
  covergroup cg_iff @(posedge clk iff en);
    cp : coverpoint n;
  endgroup
  covergroup cg_ev @(done_ev);
    cp : coverpoint n;
  endgroup
  cg_iff a = new();
  cg_ev  b = new();
  initial begin
    repeat (4) @(negedge clk) n = n + 1;
    en = 1;
    repeat (2) @(negedge clk) n = n + 1;
    -> done_ev; #1 n = n + 1; -> done_ev; #1;
    $display("iff %0.2f ev %0.2f", a.get_inst_coverage(), b.get_inst_coverage());
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "iff 25.00 ev 25.00");
}

/// A named event triggered right after `@(negedge clk)` wakes the process.
#[test]
fn named_event_after_clock_wakeup() {
    let l = lines(
        r#"
module tb;
  logic clk = 0;
  logic [1:0] x = 0;
  event ev;
  always #5 clk = ~clk;
  covergroup cg @(ev);
    cp : coverpoint x;
  endgroup
  cg c = new();
  initial begin
    @(negedge clk) x = 1; -> ev;
    @(negedge clk) x = 2; -> ev;
    @(negedge clk) x = 3; -> ev;
    #1 $display("ev %0.2f", c.get_inst_coverage());
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "ev 75.00");
}

/// A named event samples at the trigger, with the values of that moment.
#[test]
fn named_event_samples_at_the_trigger() {
    let l = lines(
        r#"
module tb;
  logic [2:0] x = 0;
  event ev;
  covergroup cg @(ev);
    c1 : coverpoint x { bins b1 = {1}; }
    c5 : coverpoint x { bins b5 = {5}; }
    c2 : coverpoint x { bins b2 = {2}; }
    c3 : coverpoint x { bins b3 = {3}; }
  endgroup
  cg c = new();
  initial begin
    #1 x = 1; -> ev; x = 5;
    #1 x = 2; -> ev; #0 x = 3;
    #1 $display("b1 %0.0f b5 %0.0f b2 %0.0f b3 %0.0f", c.c1.get_inst_coverage(), c.c5.get_inst_coverage(), c.c2.get_inst_coverage(), c.c3.get_inst_coverage());
  end
endmodule
"#,
    );
    assert_line(&l, "b1 100 b5 0 b2 100 b3 0");
}

/// A class covergroup sampled on an event of its object, with an `iff`.
#[test]
fn class_event_with_iff() {
    let l = lines(
        r#"
class mon;
  bit [2:0] n;
  bit en;
  event tick;
  covergroup cg @(tick iff en);
    cp : coverpoint n;
  endgroup
  function new(); cg = new(); endfunction
endclass
module tb;
  mon m;
  initial begin
    m = new();
    repeat (6) begin
      #1 m.n = m.n + 1; m.en = m.n[0]; -> m.tick;
    end
    #1 $display("cls %0.2f", m.cg.get_inst_coverage());
  end
endmodule
"#,
    );
    assert_line(&l, "cls 37.50");
}

/// §19.4: an embedded covergroup samples on its clocking event — a member
/// signal (`@m_z`), an edge of a member (`@(posedge clk)`), and a member
/// event (`@m_e`) — with no manual `sample()`. Each shape used to stay at
/// zero coverage: the bare form armed on no signal, and the edge form
/// armed on a same-named module signal or nothing.
#[test]
fn embedded_covergroup_samples_on_member_event() {
    let l = lines(
        r#"
class xyz;
  bit [3:0] m_x;
  bit m_z;
  covergroup cov1 @m_z;
    cp : coverpoint m_x { bins b = {3}; }
  endgroup
  function new(); cov1 = new(); endfunction
endclass
class mon;
  bit clk;
  event m_e;
  bit [1:0] x;
  covergroup cv1 @(posedge clk);
    cp : coverpoint x { bins b = {1}; }
  endgroup
  covergroup cv2 @m_e;
    cp : coverpoint x { bins b = {1}; }
  endgroup
  function new(); cv1 = new(); cv2 = new(); endfunction
endclass
module t;
  xyz o;
  mon m;
  initial begin
    o = new(); o.m_x = 3; o.m_z = 0; #1; o.m_z = 1; #1;
    m = new(); m.x = 1; #1; m.clk = 1; #1; -> m.m_e; #1;
    $display("member %0.0f edge %0.0f event %0.0f",
             o.cov1.get_inst_coverage(), m.cv1.get_inst_coverage(),
             m.cv2.get_inst_coverage());
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "member 100 edge 100 event 100");
}

/// §19.4: sequential toggles in one time step each sample, with the
/// coverpoint values of that moment; a negedge does not sample a posedge
/// covergroup. A same-named module signal is not the member clock.
#[test]
fn embedded_posedge_samples_each_toggle_not_module_signal() {
    let l = lines(
        r#"
class c;
  bit clk;
  bit [1:0] x;
  covergroup cv @(posedge clk);
    cp : coverpoint x { bins b1 = {1}; bins b2 = {2}; }
  endgroup
  function new(); cv = new(); endfunction
endclass
module t;
  logic clk = 0;
  c o;
  initial begin
    o = new(); o.x = 1;
    #1 clk = 1; #1;
    $display("module %0.0f", o.cv.get_inst_coverage());
    o.clk = 1; o.x = 2; o.clk = 0; o.clk = 1;
    $display("toggles %0.0f", o.cv.get_inst_coverage());
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "module 0");
    assert_line(&l, "toggles 100");
}

/// §19.4/§19.3: a member object's event (`@(o.ev)`) and a `ref event`
/// formal used as the clocking event (`@(e)`) sample their covergroups.
#[test]
fn member_object_event_and_ref_event_sample() {
    let l = lines(
        r#"
class inner;
  event ev;
endclass
class c;
  inner o;
  bit [1:0] x;
  covergroup cv @(o.ev);
    cp : coverpoint x { bins b = {1}; }
  endgroup
  function new(); o = new(); cv = new(); endfunction
endclass
module t;
  event ev;
  bit [1:0] x;
  covergroup cg(ref event e) @(e);
    cp : coverpoint x { bins lo = {[0:1]}; bins hi = {[2:3]}; }
  endgroup
  cg h;
  c m;
  initial begin
    m = new(); m.x = 1; #1; -> m.o.ev; #1;
    h = new(ev); x = 1; #1; -> ev; #1;
    $display("nested %0.0f ref %0.0f",
             m.cv.get_inst_coverage(), h.get_inst_coverage());
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "nested 100 ref 50");
}

/// §19.4: two objects of one class sample independently on their own
/// member clocks, and an `iff` on the embedded event gates the sample.
#[test]
fn embedded_instances_and_iff() {
    let l = lines(
        r#"
class c;
  bit clk;
  bit en;
  bit [1:0] x;
  covergroup cv @(posedge clk iff en);
    option.per_instance = 1;
    option.get_inst_coverage = 1;
    cp : coverpoint x { bins b = {1}; }
  endgroup
  function new(); cv = new(); endfunction
endclass
module t;
  c a, b;
  initial begin
    a = new(); b = new();
    a.x = 1; b.x = 1; a.en = 1; b.en = 0;
    #1 a.clk = 1; b.clk = 1; #1;
    $display("a %0.0f b %0.0f", a.cv.get_inst_coverage(), b.cv.get_inst_coverage());
    b.en = 1; b.clk = 0; #1; b.clk = 1; #1;
    $display("b2 %0.0f", b.cv.get_inst_coverage());
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "a 100 b 0");
    assert_line(&l, "b2 100");
}
