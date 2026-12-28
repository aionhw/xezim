//! IEEE 1800-2017 §6.8, §9.4.2, §14.13: a clock that is initialized in its
//! declaration has that value before time 0, so it makes no edge then. A
//! clocking block on `@(negedge clk)` took its first sample at time 0.

/// The lines starting with `T|` that `src` prints.
fn t_lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    (sim.output.iter())
        .filter_map(|o| o.message.strip_prefix("T|"))
        .map(|l| l.trim_end().to_string())
        .collect()
}

#[test]
fn the_first_clocking_event_is_the_first_edge() {
    for (clock, edge, want) in [
        ("logic clk = 0; always #5 clk = !clk;", "negedge", "10 20"),
        ("bit clk; always #5 clk = !clk;", "negedge", "10 20"),
        ("logic clk = 1; always #5 clk = !clk;", "posedge", "10 20"),
        ("logic clk = 1; always #5 clk = !clk;", "edge", "5 10 15 20"),
        ("logic clk = 0; always #5 clk = !clk;", "edge", "5 10 15 20"),
        ("logic k = 0; always #5 k = !k; wire clk = k;", "posedge", "5 15"),
    ] {
        // A plain `always` on the same edge gives the same times.
        for wait in ["always @(cb)", &format!("always @({edge} clk)")] {
            let src = format!(
                r#"`timescale 1ns/1ns
module top;
  {clock}
  logic a = 0;
  clocking cb @({edge} clk); input a; endclocking
  string s = "";
  {wait} s = {{s, $sformatf(" %0d", $time)}};
  initial begin #2 $display("T|%b", cb.a); #20 $display("T|%s", s); $finish; end
endmodule
"#
            );
            // Nothing is sampled before the first edge.
            assert_eq!(t_lines(&src), ["x".to_string(), format!(" {want}")], "{src}");
        }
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
