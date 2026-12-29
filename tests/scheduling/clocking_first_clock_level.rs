//! IEEE 1800-2017 §6.8, §9.4.2, §14.13: a clock that is initialized in its
//! declaration has that value before time 0, so it makes no edge then. A
//! clocking block on `@(negedge clk)` took its first sample at time 0.

use super::clocking_lines as t_lines;

#[test]
fn the_first_clocking_event_is_the_first_edge() {
    for (clock, edge, want) in [
        ("logic clk = 0; always #5 clk = !clk;", "negedge", "10 20"),
        ("bit clk; always #5 clk = !clk;", "negedge", "10 20"),
        ("logic clk = 1; always #5 clk = !clk;", "posedge", "10 20"),
        ("logic clk = 1; always #5 clk = !clk;", "edge", "5 10 15 20"),
        ("logic clk = 0; always #5 clk = !clk;", "edge", "5 10 15 20"),
        (
            "logic k = 0; always #5 k = !k; wire clk = k;",
            "posedge",
            "5 15",
        ),
    ] {
        // #2942. Compare both observers on the same waveform.
        let src = format!(
            r#"`timescale 1ns/1ns
module top;
  {clock}
  logic a = 0;
  clocking cb @({edge} clk); input a; endclocking
  string sampled = "", direct = "";
  always @(cb) sampled = {{sampled, $sformatf(" %0d", $time)}};
  always @({edge} clk) direct = {{direct, $sformatf(" %0d", $time)}};
  initial begin
    #2 $display("T|%b", cb.a);
    #20 $display("T|%s", sampled); $display("T|%s", direct); $finish;
  end
endmodule
"#
        );
        let times = format!(" {want}");
        assert_eq!(
            t_lines(&src),
            ["x".to_string(), times.clone(), times],
            "{src}"
        );
    }
}

/// §23.3.3: a two-state input port starts at 0 like the clock. A four-state
/// one takes the 0 from x at time 0, which is a negedge in the instance.
#[test]
fn the_clock_of_a_block_in_an_instance() {
    for (port, want) in [("bit", ["x", "1"]), ("logic", ["1", "1"])] {
        let src = format!(
            r#"`timescale 1ns/1ns
interface ifc(input {port} clk);
  logic a = 1;
  clocking cb @(negedge clk); input a; endclocking
endinterface
module top;
  logic clk = 0; always #5 clk = !clk;
  ifc i(clk);
  initial begin #7 $display("T|%b", i.cb.a); #5 $display("T|%b", i.cb.a); $finish; end
endmodule
"#
        );
        assert_eq!(t_lines(&src), want, "{src}");
    }
}

/// §14.3, §14.14. #2931–2933 and #2936 share a waveform. A change of
/// another bit or the guard alone must not wake a selected or guarded clock.
#[test]
fn selected_guarded_and_unqualified_clocks() {
    let src = r#"`timescale 1ns/1ns
module top;
  bit clk, en;
  bit [1:0] v;
  always #5 clk = !clk;
  clocking any_change @(clk); endclocking
  clocking selected @(posedge v[1]); endclocking
  clocking guarded @(posedge clk iff en); endclocking
  global clocking gc @(posedge clk iff en); endclocking
  int changes, first, second, edges, ticks, global_ticks, first_guard;
  always @(any_change) begin
    changes++;
    if (changes == 1) first = $time;
    if (changes == 2) second = $time;
  end
  always @(selected) begin edges++; $display("T|select %0d", $time); end
  always @(guarded) begin
    ticks++;
    if (ticks == 1) first_guard = $time;
  end
  always @($global_clock) begin global_ticks++; $display("T|global %0d", $time); end
  initial begin
    #2 v[0] = 1; #10 v[1] = 1; #10 en = 1;
    #16 $display("T|%0d %0d %0d %0d %0d %0d %0d",
                 first, second, changes, edges, first_guard, ticks, global_ticks);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        t_lines(src),
        ["select 12", "global 25", "global 35", "5 10 7 1 25 2 2"]
    );
}
