//! IEEE 1800-2017 §9.4.2, §14.4, §14.13: `@(posedge cb.x)`, `@(negedge cb.x)`
//! and `@(edge cb.x)` wait for that edge of the value the clocking block
//! samples. They returned at any change of it. The expected times follow from
//! Table 9-2 and the sampling edge.

/// The lines starting with `T|` that `src` prints, sorted: the order in which
/// two processes resume in one time step is not specified.
fn t_lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    let mut v: Vec<String> = (sim.output.iter())
        .filter_map(|o| o.message.strip_prefix("T|"))
        .map(|l| l.trim_end().to_string())
        .collect();
    v.sort();
    v
}

/// `ack` is sampled as 1, 0, 1, 0, 1 and 0 at 5, 15, 35, 55, 75 and 95.
const ACK: &str = r#"
  bit clk; always #5 clk = !clk;
  logic ack = 1;
  initial begin #12 ack = 0; repeat (4) #20 ack = !ack; end
"#;

/// Run one process `$body` per entry; each appends times to its own string.
fn check(decls: &str, cases: &[(&str, &str, &str)]) {
    let mut src = format!("`timescale 1ns/1ns\nmodule top;\n{ACK}\n{decls}\n");
    let mut want = Vec::new();
    for (name, body, times) in cases {
        src += &format!("  string s_{name};\n");
        src += &format!(
            "  {}\n",
            body.replace(
                "NOTE",
                &format!("s_{name} = {{s_{name}, $sformatf(\" %0d\", $time)}}")
            )
        );
        want.push(format!(
            "{name}{}{times}",
            if times.is_empty() { "" } else { " " }
        ));
    }
    src += "  initial begin #120;\n";
    for (name, ..) in cases {
        src += &format!("    $display(\"T|{name}%s\", s_{name});\n");
    }
    src += "    $finish; end\nendmodule\n";
    want.sort();
    assert_eq!(t_lines(&src), want, "{src}");
}

const CB: &str = "clocking cb @(posedge clk); input ack; endclocking";

#[test]
fn edges_of_a_clocking_input_in_a_module() {
    check(
        CB,
        &[
            (
                "pos",
                "initial forever begin @(posedge cb.ack) NOTE; end",
                "5 35 75",
            ),
            (
                "neg",
                "initial forever begin @(negedge cb.ack) NOTE; end",
                "15 55 95",
            ),
            (
                "edg",
                "initial forever begin @(edge cb.ack) NOTE; end",
                "5 15 35 55 75 95",
            ),
            (
                "any",
                "initial forever begin @(cb.ack) NOTE; end",
                "5 15 35 55 75 95",
            ),
            ("alw", "always @(posedge cb.ack) NOTE;", "5 35 75"),
            ("alwn", "always @(negedge (cb.ack)) NOTE;", "15 55 95"),
            (
                "not",
                "initial forever begin @(posedge !cb.ack) NOTE; end",
                "15 55 95",
            ),
            (
                "iff_",
                "always @(posedge cb.ack iff $time > 40) NOTE;",
                "75",
            ),
            (
                "rep",
                "initial begin #7 repeat (2) @(posedge cb.ack); NOTE; end",
                "75",
            ),
            (
                "lst",
                "always @(posedge cb.ack or negedge ack) NOTE;",
                "5 12 35 52 75 92",
            ),
            (
                "tsk",
                "task w; @(negedge cb.ack); endtask initial begin #17 w; NOTE; end",
                "55",
            ),
            (
                "ia",
                "int q; initial begin #7 q = @(posedge cb.ack) 1; NOTE; end",
                "35",
            ),
            (
                "nba",
                "int r; initial begin #17 r <= @(negedge cb.ack) 1; @(r) NOTE; end",
                "55",
            ),
        ],
    );
}

#[test]
fn an_edge_looks_at_the_least_significant_bit_of_the_sample() {
    // Sampled as 0001, 1001, 1000, 0000 and 0011 at 5, 15, 35, 55 and 75.
    let v = r#"
  logic [3:0] v = 1;
  initial begin #12 v[3] = 1; #20 v[0] = 0; #20 v[3] = 0; #20 v = 3; end
  logic [99:0] w; assign w = {v[3], 95'b0, v};
  clocking cb @(posedge clk); input v, w; endclocking"#;
    check(
        v,
        &[
            (
                "pos",
                "initial begin #7; forever begin @(posedge cb.v) NOTE; end end",
                "75",
            ),
            (
                "neg",
                "initial begin #7; forever begin @(negedge cb.v) NOTE; end end",
                "35",
            ),
            (
                "edg",
                "initial begin #7; forever begin @(edge cb.v) NOTE; end end",
                "35 75",
            ),
            (
                "any",
                "initial begin #7; forever begin @(cb.v) NOTE; end end",
                "15 35 55 75",
            ),
            (
                "bitp",
                "initial begin #7; forever begin @(posedge cb.v[3]) NOTE; end end",
                "15",
            ),
            (
                "bitn",
                "initial begin #7; forever begin @(negedge cb.v[3]) NOTE; end end",
                "55",
            ),
            (
                "wide",
                "initial begin #7; forever begin @(posedge cb.w) NOTE; end end",
                "75",
            ),
        ],
    );
}

#[test]
fn a_two_state_input_starts_at_zero() {
    // 0 at the first sample is no negedge, and no change.
    let b = r#"
  bit b; initial begin #22 b = 1; #20 b = 0; end
  clocking cb @(posedge clk); input b, a = b; endclocking"#;
    check(
        b,
        &[
            (
                "neg",
                "initial forever begin @(negedge cb.b) NOTE; end",
                "45",
            ),
            ("nega", "always @(negedge cb.a) NOTE;", "45"),
            ("any", "initial forever begin @(cb.b) NOTE; end", "25 45"),
            (
                "pos",
                "initial forever begin @(posedge cb.b) NOTE; end",
                "25",
            ),
        ],
    );
}

#[test]
fn transitions_through_x_and_z() {
    // Sampled as 0, x, 1, z, x, 0, z and 0 at 5, 15, ... 75.
    let v = r#"
  logic v = 0;
  initial begin
    #12 v = 'x; #10 v = 1; #10 v = 'z; #10 v = 'x; #10 v = 0; #10 v = 'z; #10 v = 0;
  end
  clocking cb @(posedge clk); input v; endclocking"#;
    check(
        v,
        &[
            (
                "pos",
                "initial begin #7; forever begin @(posedge cb.v) NOTE; end end",
                "15 25 65",
            ),
            (
                "neg",
                "initial begin #7; forever begin @(negedge cb.v) NOTE; end end",
                "35 55 75",
            ),
        ],
    );
}

#[test]
fn renamed_selected_and_computed_inputs() {
    let v = r#"
  logic [3:0] bus; assign bus = {1'b1, ack, 2'b01};
  wire w; assign w = ack;
  clocking cb @(posedge clk);
    input a = ack, s = bus[2], n = !ack; inout w;
  endclocking
  for (genvar g = 0; g < 2; g++) begin : gn
    logic v; assign v = ack ^ g;
    clocking cb @(posedge clk); input v; endclocking
  end"#;
    check(
        v,
        &[
            ("ren", "always @(posedge cb.a) NOTE;", "5 35 75"),
            (
                "sel",
                "initial forever begin @(negedge cb.s) NOTE; end",
                "15 55 95",
            ),
            ("cmp", "always @(posedge cb.n) NOTE;", "15 55 95"),
            ("ino", "always @(posedge cb.w) NOTE;", "5 35 75"),
            ("gen0", "always @(posedge gn[0].cb.v) NOTE;", "5 35 75"),
            ("gen1", "always @(posedge gn[1].cb.v) NOTE;", "15 55 95"),
        ],
    );
}

/// A driver waits through its virtual interface. `v` is sampled as 0001, 1001,
/// 1000, 0000 and 0011 at 5, 15, 35, 55 and 75.
fn through_a_virtual_interface(cases: &[(&str, &str, &str)]) {
    let mut src = String::from(
        r#"
`timescale 1ns/1ns
interface ifc(input bit clk);
  logic ack = 1;
  logic [3:0] v = 1;
  clocking cb @(posedge clk); input ack, v; endclocking
  modport mp(clocking cb);
endinterface
class pick; int i = 2; endclass
class drv;
  virtual ifc vif;
  virtual ifc.mp vmp;
  int idx = 3;
  static int sidx = 3;
  localparam int TOP = 3;
  pick p = new;
  function int top(); return 3; endfunction
"#,
    );
    let mut calls = String::new();
    let mut want = Vec::new();
    for (name, wait, times) in cases {
        src += &format!(
            "  task automatic {name}(int n);\n    string s;\n    \
             fork #110; begin #7; forever begin {wait} s = {{s, $sformatf(\" %0d\", $time)}}; end end join_any\n    \
             $display(\"T|{name}%s\", s);\n  endtask\n"
        );
        calls += &format!(" d.{name}(3);");
        want.push(format!(
            "{name}{}{times}",
            if times.is_empty() { "" } else { " " }
        ));
    }
    src += &format!(
        r#"endclass
module top;
{ACK}
  ifc i(clk);
  assign i.ack = ack;
  initial begin #12 i.v[3] = 1; #20 i.v[0] = 0; #20 i.v[3] = 0; #20 i.v = 3; end
  drv d = new;
  initial begin d.vif = i; d.vmp = i; fork{calls} join $finish; end
endmodule
"#
    );
    want.sort();
    assert_eq!(t_lines(&src), want, "{src}");
}

#[test]
fn edges_of_a_clocking_input_through_a_virtual_interface() {
    through_a_virtual_interface(&[
        ("pos", "@(posedge vif.cb.ack);", "35 75"),
        ("neg", "@(negedge vif.cb.ack);", "15 55 95"),
        ("mp", "@(posedge vmp.cb.ack);", "35 75"),
        ("thisp", "@(posedge this.vif.cb.ack);", "35 75"),
        (
            "both",
            "@(posedge vif.cb.ack); @(negedge vif.cb.ack);",
            "55 95",
        ),
        ("vec", "@(posedge vif.cb.v);", "75"),
    ]);
}

/// §9.4.2, §25.9: in a class method the edge of a bit or part select is the
/// edge of the selected value, for a clocking input and for a signal. It was
/// judged on the whole vector.
#[test]
fn edges_of_a_select_in_a_class_method() {
    through_a_virtual_interface(&[
        ("bitp", "@(posedge vif.cb.v[3]);", "15"),
        ("bitn", "@(negedge vif.cb.v[3]);", "55"),
        ("bita", "@(vif.cb.v[3]);", "15 55"),
        ("part", "@(posedge vif.cb.v[3:1]);", "75"),
        ("paren", "@(posedge (vif.cb.v[3]));", "15"),
        ("prop", "@(posedge vif.cb.v[idx]);", "15"),
        ("obj", "@(posedge vif.cb.v[p.i + 1]);", "15"),
        ("arg", "@(posedge vif.cb.v[n]);", "15"),
        ("stat", "@(posedge vif.cb.v[sidx]);", "15"),
        ("cons", "@(posedge vif.cb.v[TOP]);", "15"),
        ("func", "@(posedge vif.cb.v[top()]);", "15"),
        ("oper", "@(posedge (vif.cb.v[idx] & !vif.cb.v[2]));", "15"),
        ("down", "@(negedge vif.cb.v[idx -: 1]);", "55"),
        ("raw", "@(posedge vif.v[3]);", "12"),
        ("rawn", "@(negedge vif.v[idx]);", "52"),
        ("rawa", "@(vif.v[3]);", "12 52"),
        (
            "lst",
            "@(posedge vif.cb.v[3] or posedge vif.cb.v[0]);",
            "15 75",
        ),
    ]);
}

/// The same in a class declared in a module, which names the module's block
/// and signals directly. The wait on the block returned at once.
#[test]
fn edges_of_a_select_in_a_method_of_a_module_class() {
    let src = r#"
`timescale 1ns/1ns
module top;
  bit clk; always #5 clk = !clk;
  logic [3:0] v = 1;
  initial begin #12 v[3] = 1; #20 v[0] = 0; #20 v[0] = 1; end
  clocking cb @(posedge clk); input v; endclocking
  class k;
    int n = 3;
    logic [3:0] own = 0;
    task a; repeat (3) begin @(posedge cb.v[3]); $display("T|a %0d", $time); end endtask
    task b; repeat (3) begin @(posedge cb.v[n]); $display("T|b %0d", $time); end endtask
    task c; repeat (3) begin @(posedge v[n]); $display("T|c %0d", $time); end endtask
    task d; repeat (3) begin @(posedge own[2]); $display("T|d %0d", $time); end endtask
    task w; #42 own[1] = 1; #10 own[2] = 1; endtask
  endclass
  k o = new;
  initial begin #7 fork o.a; o.b; o.c; o.d; o.w; join_none #90 $finish; end
endmodule
"#;
    assert_eq!(t_lines(src), ["a 15", "b 15", "c 12", "d 59"]);
}
