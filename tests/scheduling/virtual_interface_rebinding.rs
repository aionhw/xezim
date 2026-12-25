//! IEEE 1800-2017 §9.4.2, §25.9: an event control reads the virtual interface
//! when the wait starts. A process that waits in a loop kept the interface of
//! its first wait, and the compiled assignment of an element of an array of
//! virtual interfaces did not bind it, so a wait on that element never ended.

/// The lines starting with `T|` that `src` prints.
fn t_lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    (sim.output.iter())
        .filter_map(|o| o.message.strip_prefix("T|"))
        .map(|l| l.trim_end().to_string())
        .collect()
}

const IFC: &str = "`timescale 1ns/1ns
interface ifc(input bit clk);
  logic a = 0;
  clocking cb @(posedge clk); input a; endclocking
endinterface
";

/// `NOTE` appends the time to the list printed at 60; `j.a` rises at 12.
fn check(body: &str, want: &str) {
    let src = format!(
        r#"{IFC}
module top;
  bit clk; always #5 clk = !clk;
  ifc i(clk), j(clk);
  string s = ""; int k = 1;
  {body}
  initial #12 j.a = 1;
  initial begin #60 $display("T|%s", s); $finish; end
endmodule
"#,
        body = body.replace("NOTE", "s = {s, $sformatf(\" %0d\", $time)}")
    );
    assert_eq!(t_lines(&src), [format!(" {want}")], "{src}");
}

#[test]
fn an_element_of_an_array_of_virtual_interfaces() {
    for (decl, element) in [
        ("virtual ifc x[2];", "x[1]"),
        ("virtual ifc x[2];", "x[k]"),
        ("virtual ifc x[3:1];", "x[3]"),
        ("typedef virtual ifc vt; vt x[2];", "x[1]"),
        ("virtual ifc x;", "x"),
    ] {
        for (body, want) in [
            ("initial begin X = j; #7 @(posedge X.a) NOTE; end", "12"),
            ("initial begin X = j; #7 @(posedge X.cb.a) NOTE; end", "15"),
            ("initial begin X = i; #7 X = j; @(posedge X.a) NOTE; end", "12"),
            ("initial begin X = j; forever begin @(posedge X.a); NOTE; end end", "12"),
            ("initial #1 X = j; initial begin #7 @(posedge X.a) NOTE; end", "12"),
            ("always @(posedge clk) X = j; initial begin #7 @(posedge X.a) NOTE; end", "12"),
            ("initial X = j; always begin #1 @(posedge X.a); NOTE; end", "12"),
            ("initial begin X = j; #7 @(X.cb); if (X.cb.a) NOTE; end", "15"),
        ] {
            check(&format!("{decl} {}", body.replace('X', element)), want);
        }
    }
}

/// `i.a` rises at 10, 20 and 30, `j.a` at 13, 23 and 33; the interface is
/// changed from `i` to `j` at 22.
#[test]
fn a_loop_follows_the_new_interface() {
    let drive = "initial #10 forever begin i.a = 1; #5 i.a = 0; #5; end \
                 initial #13 forever begin j.a = 1; #5 j.a = 0; #5; end";
    let class = |task: &str| {
        format!(
            "{IFC}class drv;
  virtual ifc vif; string s = \"\";
  task run; {} endtask
endclass
module top;
  bit clk; always #5 clk = !clk;
  ifc i(clk), j(clk); drv d = new;
  {drive}
  initial begin d.vif = i; fork d.run; join_none #22 d.vif = j; #17 $display(\"T|%s\", d.s); $finish; end
endmodule
",
            task.replace("NOTE", "s = {s, $sformatf(\" %0d\", $time)}")
        )
    };
    for (task, want) in [
        // A wait that started on the old interface ends there.
        ("forever begin @(posedge vif.a); NOTE; end", " 10 20 30 33"),
        ("forever begin @(posedge vif.a); NOTE; #2; end", " 10 20 23 33"),
        ("while (1) begin @(posedge vif.a); NOTE; #2; end", " 10 20 23 33"),
        ("repeat (9) begin @(posedge vif.a); NOTE; #2; end", " 10 20 23 33"),
        ("forever begin @(posedge this.vif.a iff vif.a) NOTE; #2; end", " 10 20 23 33"),
        // §9.4.3: a `wait` looks again when the handle changes.
        ("forever begin wait (vif.a); NOTE; wait (!vif.a); end", " 10 20 23 33"),
    ] {
        let src = class(task);
        assert_eq!(t_lines(&src), [want], "{src}");
    }
    for process in [
        "always begin @(posedge v.a); NOTE; #2; end",
        "initial forever begin @(posedge v.a); NOTE; #2; end",
        "initial begin #1; forever begin @(posedge v.a); NOTE; #2; end end",
    ] {
        let src = format!(
            "{IFC}module top;
  bit clk; always #5 clk = !clk;
  ifc i(clk), j(clk); virtual ifc v = i; string s = \"\";
  {drive}
  {}
  initial #22 v = j;
  initial begin #39 $display(\"T|%s\", s); $finish; end
endmodule
",
            process.replace("NOTE", "s = {s, $sformatf(\" %0d\", $time)}")
        );
        assert_eq!(t_lines(&src), [" 10 20 23 33"], "{src}");
    }
}
