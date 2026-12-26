//! IEEE 1800-2017 §14.4, §14.16: the skew an output declares applies in the
//! block of every scope. In an instance, a generate block or a module beside
//! other design units, a drive made between two clocking events took no skew,
//! and a drive through an indexed scope (`i[1].cb.o`) did nothing.

/// The lines starting with `T|` that `src` prints.
fn t_lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    (sim.output.iter())
        .filter_map(|o| o.message.strip_prefix("T|"))
        .map(|l| l.trim_end().to_string())
        .collect()
}

/// `drive` runs at 20 and the output that `probe` names rises at `at`.
fn check(output: &str, drive: &str, probe: &str, at: u32) {
    let block = format!("clocking cb @(posedge clk); {output} endclocking");
    let src = format!(
        r#"`timescale 1ns/1ns
interface ifc(input bit clk); logic o = 0, p = 0; {block} endinterface
class drv; virtual ifc vif; task put; vif.cb.o <= 1; endtask endclass
module sub(input bit clk); logic o = 0, p = 0; {block} task put; cb.o <= 1; endtask endmodule
module unused; logic o = 0; endmodule
module top;
  bit clk; always #5 clk = !clk; logic o = 0, p = 0; {block}
  ifc i(clk); ifc ia[2](clk); sub s(clk); drv d = new; virtual ifc v;
  for (genvar g = 0; g < 2; g++) begin : G logic o = 0, p = 0; {block} end
  if (1) begin : H logic o = 0, p = 0; {block} end
  initial begin d.vif = i; v = i; #20 {drive} end
  always @(posedge {probe}) begin $display("T|%0d", $time); $finish; end
  initial #90 $finish;
endmodule
"#
    );
    assert_eq!(t_lines(&src), [at.to_string()], "{src}");
}

const DRIVES: [(&str, &str); 9] = [
    ("cb.o <= 1;", "o"),
    ("i.cb.o <= 1;", "i.o"),
    ("v.cb.o <= 1;", "i.o"),
    ("d.put();", "i.o"),
    ("s.cb.o <= 1;", "s.o"),
    ("s.put();", "s.o"),
    ("ia[1].cb.o <= 1;", "ia[1].o"),
    ("G[1].cb.o <= 1;", "G[1].o"),
    ("H.cb.o <= 1;", "H.o"),
];

#[test]
fn an_outputs_own_skew_in_every_scope() {
    for (drive, probe) in DRIVES {
        check("output #2 o; output #3 p;", drive, probe, 27);
        check(
            "default output #1; output #2 o; output p;",
            drive,
            probe,
            27,
        );
        check(
            "default output #2; output o; output #3 p;",
            drive,
            probe,
            27,
        );
        check("output o; output #3 p;", drive, probe, 25);
    }
}

#[test]
fn an_outputs_own_edge_skew_in_every_scope() {
    for (drive, probe) in DRIVES {
        check("output negedge o; output #3 p;", drive, probe, 30);
        check("output negedge #1 o; output #3 p;", drive, probe, 31);
    }
}
