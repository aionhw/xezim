//! IEEE 1800-2017 §14.3, §14.13, §16.13: a clocking block or an assertion on
//! an edge of another block's input (`@(posedge cb.a)`) runs when that block
//! samples the edge. The assertion followed the raw net, and the clocking
//! block had no event at all.

/// The lines starting with `T|` that `src` prints.
fn t_lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    (sim.output.iter())
        .filter_map(|o| o.message.strip_prefix("T|"))
        .map(|l| l.trim_end().to_string())
        .collect()
}

/// `a` and `i.a` are sampled as 0, 1, 0, 1 and 0 at 5, 15, 35, 55 and 75.
/// `NOTE` in `body` appends the time to the list the module prints at the end.
fn check(body: &str, want: &str) {
    let src = format!(
        r#"`timescale 1ns/1ns
interface ifc(input bit clk);
  logic a = 0;
  clocking cb @(posedge clk); input a; endclocking
endinterface
module top;
  bit clk; always #5 clk = !clk;
  logic a = 0;
  logic [7:0] cnt = 0; always #1 cnt++;
  ifc i(clk);
  clocking cb @(posedge clk); input a; endclocking
  initial begin #12 a = 1; i.a = 1; repeat (3) #20 begin a = !a; i.a = !i.a; end end
  string s = "";
  {body}
  initial begin #90 $display("T|%s", s); $finish; end
endmodule
"#,
        body = body.replace("NOTE", "s = {s, $sformatf(\" %0d\", $time)}")
    );
    assert_eq!(t_lines(&src), [format!(" {want}")], "{src}");
}

#[test]
fn an_assertion_clocked_by_a_clocking_input() {
    for (body, want) in [
        ("assert property (@(posedge cb.a) 1) NOTE;", "15 55"),
        ("assert property (@(negedge cb.a) 1) NOTE;", "5 35 75"),
        ("assert property (@(edge cb.a) 1) NOTE;", "5 15 35 55 75"),
        ("assert property (@(cb.a) 1) NOTE;", "5 15 35 55 75"),
        ("assert property (@(posedge i.cb.a) 1) NOTE;", "15 55"),
        ("assert property (@(posedge top.i.cb.a) 1) NOTE;", "15 55"),
        ("assert property (@(posedge cb.a or negedge i.cb.a) 1) NOTE;", "5 15 35 55 75"),
        ("cover property (@(posedge cb.a) 1) NOTE;", "15 55"),
        ("sequence q; @(posedge cb.a) 1; endsequence always @(q) NOTE;", "15 55"),
        ("property p; @(posedge cb.a) 1; endproperty assert property (p) NOTE;", "15 55"),
        // The procedural form takes its clock from the block.
        ("always @(posedge cb.a) assert property (1) NOTE;", "15 55"),
        // §16.13.1: from the clock edge to the next edge of the sample.
        ("assert property (@(posedge clk) a ##1 @(posedge cb.a) 1) NOTE;", "55 55"),
        // §16.5.1: as an operand, a clocking input is what the block sampled.
        ("assert property (@(posedge clk) !cb.a) else NOTE;", "15 25 55 65"),
        ("assert property (@(cb) !a) else NOTE;", "15 25 55 65"),
    ] {
        check(body, want);
    }
}

#[test]
fn a_clocking_block_clocked_by_a_clocking_input() {
    for (event, want) in [
        ("posedge cb.a", "15 55"),
        ("negedge cb.a", "5 35 75"),
        ("edge cb.a", "5 15 35 55 75"),
        ("posedge i.cb.a", "15 55"),
        ("posedge top.cb.a", "15 55"),
    ] {
        let block = format!("clocking c2 @({event}); input cnt; endclocking");
        check(&format!("{block} always @(c2) NOTE;"), want);
        check(&format!("{block} initial forever begin @(c2); NOTE; end"), want);
        check(&format!("{block} initial forever @(c2.cnt) NOTE;"), want);
    }
    // The order of the declarations does not matter, nor a third block.
    check(
        "clocking c3 @(posedge c2.k); input cnt; endclocking \
         clocking c2 @(edge cb.a); input k = a; endclocking always @(c3) NOTE;",
        "15 55",
    );
    // §14.4: the default skew is one step before the block's own event.
    check(
        "clocking c2 @(posedge cb.a); input cnt; endclocking \
         always @(c2) if (c2.cnt == $time - 1) NOTE;",
        "15 55",
    );
    // §14.16: a drive waits for the block's event, then for its skew.
    check(
        "logic o = 0; clocking c2 @(posedge cb.a); output #2 o; endclocking \
         initial begin #20 c2.o <= 1; end always @(posedge o) NOTE;",
        "57",
    );
}
