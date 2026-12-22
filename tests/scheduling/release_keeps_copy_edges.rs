//! §10.6.2, §9.4.2: `release` of one of several continuous copies of a
//! clock affects that copy only. `a` and `b` both follow `clk`; `a` is forced
//! and then released in the time slot of a clock change, ahead of it. A net
//! takes its driver's value again at once, a variable at the driver's next
//! update, and either way `b`, never forced, keeps seeing every change of
//! `clk`. Whether `a` also sees the brief return to 1 before the clock falls
//! depends on the order of the two processes in that slot, a legal race, so
//! `a` may count one more rising edge (and two more changes) than the clock.
//! Verilator 5.046 counts the release edge.

fn run(decl: &str, any_change: bool) -> (Vec<i64>, Vec<i64>) {
    let counters = if any_change {
        "always @(a) ca++;\n  always @(b) cb++;"
    } else {
        ""
    };
    let src = format!(
        r#"
module top;
  logic clk = 0;
  int nt = 0, na = 0, nb = 0, ca = 0, cb = 0;
  {decl} a, b;
  assign a = clk;
  assign b = clk;
  always #5 clk = ~clk;
  always @(posedge clk) nt++;
  always @(posedge a) na++;
  always @(posedge b) nb++;
  {counters}
  initial begin
    force a = 1'b0;
    #100 release a;
  end
  initial begin
    #98 $display("T|%0d %0d %0d %0d %0d", nt, na, nb, ca, cb);
    #100 $display("T|%0d %0d %0d %0d %0d", nt, na, nb, ca, cb);
    $finish;
  end
endmodule
"#
    );
    let result = xezim::simulate(&src, 1_000).unwrap();
    let rows: Vec<Vec<i64>> = result
        .output
        .iter()
        .filter_map(|entry| entry.message.strip_prefix("T|"))
        .map(|row| row.split(' ').map(|n| n.parse().unwrap()).collect())
        .collect();
    assert_eq!(rows.len(), 2, "{decl}: {rows:?}");
    (rows[0].clone(), rows[1].clone())
}

#[test]
fn releasing_one_copy_keeps_the_other_copies_edges() {
    let mut wrong = Vec::new();
    for decl in ["wire", "logic"] {
        for any_change in [false, true] {
            let (before, after) = run(decl, any_change);
            let d: Vec<i64> = after.iter().zip(&before).map(|(x, y)| x - y).collect();
            // From 98 to 198: ten rising edges of `clk` and twenty changes.
            let ok = before[..3] == [10, 0, 10]
                && d[0] == 10
                && d[2] == 10
                && (d[1] == 10 || d[1] == 11)
                && (!any_change || (d[4] == 20 && d[3] == 2 * d[1] - 1));
            if !ok {
                wrong.push(format!(
                    "{decl}, @(a)/@(b) counters {any_change}: {before:?} -> {after:?}"
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "counts (clk, posedge a, posedge b, @(a), @(b)) at 98 -> 198:\n{}",
        wrong.join("\n")
    );
}
