//! Regressions for structural timing, scope binding and resolver checks.

use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Design(PathBuf);

impl Design {
    fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "xezim-timing-scope-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        for (name, contents) in files {
            std::fs::write(path.join(name), contents).unwrap();
        }
        Self(path)
    }

    fn run(&self, args: &[&str]) -> String {
        assert_output(self.command(args).output().unwrap(), true)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xezim"));
        command.current_dir(&self.0).arg("--no-cache").args(args);
        command
    }
}

impl Drop for Design {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn assert_output(output: Output, success: bool) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.success(), success, "{stdout}\n{stderr}");
    format!("{stdout}\n{stderr}")
}

fn contains_lines(output: &str, lines: &[&str]) {
    for line in lines {
        assert!(
            output.lines().any(|actual| actual.trim() == *line),
            "{line:?}: {output}"
        );
    }
}

/// §10.3.3, §28.16, §29.2
#[test]
fn structural_delay_modes_survive_artifacts() {
    let design = Design::new(&[(
        "top.sv",
        r#"`timescale 1ps/1ps
primitive wire_udp(o, a);
  output o;
  input a;
  table
    0 : 0;
    1 : 1;
  endtable
endprimitive
module t;
  reg a = 0;
  wire ca, gate, udp;
  assign #5 ca = a;
  buf #11 g(gate, a);
  wire_udp #7 u(udp, a);
  always @(ca) $display("TRACE %0t ca=%b", $time, ca);
  always @(gate) $display("TRACE %0t gate=%b", $time, gate);
  always @(udp) $display("TRACE %0t udp=%b", $time, udp);
  initial begin #20 a = 1; #20 $finish; end
endmodule
"#,
    )]);
    let normal = design.run(&["top.sv"]);
    contains_lines(
        &normal,
        &["TRACE 25 ca=1", "TRACE 27 udp=1", "TRACE 31 gate=1"],
    );
    for (mode, arrival) in [("+delay_mode_zero", 20), ("+delay_mode_unit", 21)] {
        let one_step = design.run(&["top.sv", mode]);
        design.run(&["--compile", "-o", "top.xzc", "top.sv", mode]);
        let staged = design.run(&["top.xzc"]);
        for name in ["ca", "udp", "gate"] {
            let wanted = format!("TRACE {arrival} {name}=1");
            contains_lines(&one_step, &[&wanted]);
            contains_lines(&staged, &[&wanted]);
        }
        let overridden = design.run(&["top.xzc", "+delay_mode_path"]);
        contains_lines(
            &overridden,
            &["TRACE 25 ca=1", "TRACE 27 udp=1", "TRACE 31 gate=1"],
        );
    }
}

/// IEEE 1801 power-domain initialization.
#[test]
fn power_up_in_the_first_active_region_keeps_clock_init() {
    let design = Design::new(&[
        (
            "top.sv",
            r#"module top;
  import UPF::*;
  logic clk;

  initial begin
    clk = 0;
    forever #5 clk = ~clk;
  end

  initial begin
    supply_on("VDD", 1.0);
    supply_on("VSS", 0.0);
    #100;
    if (clk === 1'b0 || clk === 1'b1) $display("PASS: clk toggling (clk = %b at t=100)", clk);
    else $error("FAIL: clk = %b at t=100; time-0 write was lost before power-up", clk);
    $finish;
  end
endmodule
"#,
        ),
        (
            "top.upf",
            r#"upf_version 4.0
set_design_top top
create_supply_net VDD
create_supply_net VSS
create_power_domain PD_TOP -include_scope
set_domain_supply_net PD_TOP -primary_power_net VDD -primary_ground_net VSS
"#,
        ),
    ]);
    let output = design.run(&["-s", "top", "--upf", "top.upf", "--error-exit", "top.sv"]);
    assert!(output.contains("PASS: clk toggling"), "{output}");
}

/// §9.2.2.2, §9.2.2.3
#[test]
fn exclusive_process_driver_checks_include_children() {
    let design = Design::new(&[(
        "top.sv",
        r#"module dut(input logic en, d, output logic q);
    initial q = 0;
    always_latch q = d;
endmodule

module tb;
    logic en, d;
    wire q;
    dut u(en, d, q);
endmodule
"#,
    )]);
    for top in ["dut", "tb"] {
        let output = assert_output(
            design
                .command(&["--compile", "-s", top, "top.sv"])
                .output()
                .unwrap(),
            false,
        );
        assert!(
            output
                .contains("written by an always_comb or always_latch block and by another process"),
            "{output}"
        );
    }
}

/// §9.2.2.1, §9.4.2
#[test]
fn leading_event_waits_see_first_structural_transition() {
    let design = Design::new(&[(
        "top.sv",
        r#"module top;
  logic drive = 0;
  wire a;
  buf b(a, drive);
  int plain, suspended, parallel_waiter, initial_waiter, implicit_waiter;
  supply1 rail;
  always @(a) plain++;
  always @(a) begin #0; suspended++; end
  always @(a) begin #0; parallel_waiter++; end
  initial begin @(a); #0; initial_waiter++; end
  always @(rail) begin #0; implicit_waiter++; end
  initial begin
    #1 $display("startup %0d %0d %0d %0d %0d", plain, suspended, parallel_waiter, initial_waiter, implicit_waiter);
    drive = 1;
    #1 $display("later %0d %0d %0d %0d %0d", plain, suspended, parallel_waiter, initial_waiter, implicit_waiter);
    $finish;
  end
endmodule
"#,
    )]);
    let output = design.run(&["top.sv"]);
    contains_lines(&output, &["startup 1 1 1 1 1", "later 2 2 2 1 1"]);
}

/// §18.5.9, §18.5.11
#[test]
fn inactive_constraint_does_not_bound_object_index() {
    let design = Design::new(&[
        (
            "implication.sv",
            r#"class item;
  rand bit [6:0] x;
endclass
class c;
  rand int pick;
  rand bit [6:0] probe;
  rand item h[1:3];
  rand bit [4:0] w[2:5];
  constraint k { pick == 99; (pick < 4) -> probe == h[pick].x; }
  constraint s { w.sum() with (int'(item) * item.index) == 120; }
  function new();
    foreach (h[i]) h[i] = new();
  endfunction
endclass
module top;
  initial begin
    c o = new;
    int ok = o.randomize();
    $display("ok=%0d pick=%0d", ok, o.pick);
  end
endmodule
"#,
        ),
        (
            "conditional.sv",
            r#"class item;
  rand bit [6:0] x;
endclass
class c;
  rand int pick;
  rand bit [6:0] probe;
  rand item h[1:3];
  rand bit [4:0] w[2:5];
  constraint k { pick == 99; if (pick < 4) { probe == h[pick].x; } }
  constraint s { w.sum() with (int'(item) * item.index) == 120; }
  function new();
    foreach (h[i]) h[i] = new();
  endfunction
endclass
module top;
  initial begin
    c o = new;
    int ok = o.randomize();
    $display("ok=%0d pick=%0d", ok, o.pick);
  end
endmodule
"#,
        ),
        (
            "active.sv",
            r#"class item;
  rand bit [6:0] x;
endclass
class c;
  rand int pick;
  rand bit [6:0] probe;
  rand item h[1:3];
  rand bit [4:0] w[2:5];
  constraint k { pick == 2; (pick < 4) -> probe == h[pick].x; }
  constraint s { w.sum() with (int'(item) * item.index) == 120; }
  function new();
    foreach (h[i]) h[i] = new();
  endfunction
endclass
module top;
  initial begin
    c o = new;
    int ok = o.randomize();
    $display("ok=%0d pick=%0d", ok, o.pick);
  end
endmodule
"#,
        ),
    ]);
    for file in ["implication.sv", "conditional.sv"] {
        contains_lines(&design.run(&[file, "+seed=1"]), &["ok=1 pick=99"]);
    }
    contains_lines(&design.run(&["active.sv", "+seed=1"]), &["ok=1 pick=2"]);
}

/// §10.3.3, §32.4.4
#[test]
fn sdf_bit_interconnect_preserves_assignment_delay_and_rejection() {
    let design = Design::new(&[
        (
            "top.sv",
            r#"`timescale 1ps/1ps
module recv(input [4:6] a);
endmodule
module t;
  reg [4:6] v = 0;
  assign #5 r.a = v;
  recv r();
  initial begin
    $sdf_annotate("d.sdf", t);
    #100 v = 3'b111;
    #100 $finish;
  end
  always @(r.a) if ($time > 0) $display("%0d ps a=%b", $time, r.a);
endmodule
"#,
        ),
        (
            "pulse.sv",
            r#"`timescale 1ps/1ps
module recv(input [4:6] a);
endmodule
module t;
  reg [4:6] v = 0;
  assign #5 r.a = v;
  recv r();
  initial begin
    $sdf_annotate("d.sdf", t);
    #100 v = 3'b111;
    #3 v = 3'b000;
    #100 $finish;
  end
  always @(r.a) if ($time > 0) $display("%0d ps a=%b", $time, r.a);
endmodule
"#,
        ),
        (
            "d.sdf",
            r#"(DELAYFILE (DESIGN "t") (TIMESCALE 1ps)
  (CELL (CELLTYPE "t") (INSTANCE)
    (DELAY (ABSOLUTE (INTERCONNECT v[6] r.a[6] (30))))))
"#,
        ),
    ]);
    let output = design.run(&["-s", "t", "top.sv"]);
    contains_lines(&output, &["105 ps a=110", "135 ps a=111"]);
    let pulse = design.run(&["-s", "t", "pulse.sv"]);
    assert!(!pulse.contains("a=110"), "{pulse}");
}

/// §13.3, §16.3
#[test]
fn package_task_coverage_uses_declaration_file() {
    let design = Design::new(&[
        (
            "pkg.sv",
            r#"package tp;
  task automatic chk(input int v);
    a_task : assert (v >= 0);
  endtask
  class K;
    function void m(int v);
      a_cls : assert (v < 9);
    endfunction
  endclass
endpackage
"#,
        ),
        (
            "timed.sv",
            r#"package tp;
  task automatic chk(input int v);
    #0;
    a_task : assert (v >= 0);
  endtask
  class K;
    function void m(int v);
      a_cls : assert (v < 9);
    endfunction
  endclass
endpackage
"#,
        ),
        (
            "top.sv",
            r#"module top;
  import tp::*;
  initial begin
    K k = new;
    chk(1); k.m(2);
  end
endmodule
"#,
        ),
    ]);
    for (file, line) in [("pkg.sv", 3), ("timed.sv", 4)] {
        assert_output(
            design
                .command(&[file, "top.sv"])
                .env("XEZIM_COV_DB", "cov.json")
                .output()
                .unwrap(),
            true,
        );
        let coverage: serde_json::Value =
            serde_json::from_slice(&std::fs::read(design.0.join("cov.json")).unwrap()).unwrap();
        let task = coverage["assertions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"] == "a_task")
            .unwrap();
        assert_eq!(task["file"], file, "{task}");
        assert_eq!(task["line"], line, "{task}");
    }
}

/// §21.6
#[test]
fn seed_switches_do_not_create_hdl_plusargs() {
    let design = Design::new(&[(
        "top.sv",
        r#"module top;
  string s;
  initial begin
    if ($test$plusargs("seed")) $display("sees seed plusarg");
    if ($value$plusargs("seed=%s", s)) $display("seed=%s", s);
  end
endmodule
"#,
    )]);
    for switch in ["-sv_seed", "-svseed", "-seed"] {
        let output = design.run(&["top.sv", "+seed=7", switch, "42"]);
        contains_lines(&output, &["[xezim] seed: 42", "seed=7"]);
        let only_switch = design.run(&["top.sv", switch, "42"]);
        assert!(!only_switch.contains("sees seed plusarg"), "{only_switch}");
    }
    std::fs::write(design.0.join("seed.f"), "top.sv\n-sv_seed=5\n").unwrap();
    let output = design.run(&["-f", "seed.f"]);
    contains_lines(&output, &["[xezim] seed: 5"]);
    assert!(!output.contains("sees seed plusarg"), "{output}");
    let output = design.run(&["top.sv", "-sv_seed", "random"]);
    assert!(output.contains("[xezim] random seed:"), "{output}");
    assert!(!output.contains("sees seed plusarg"), "{output}");
}

/// §4.5, §9.2.2.2
#[test]
fn observer_runs_after_last_propagation_pass() {
    let design = Design::new(&[(
        "top.sv",
        r#"module top;
  logic [3:0] a = 0;
  wire [3:0] b = a;
  always @* assert (b == 0) else $display("T|fail|%0t|%0d", $time, b);
  initial begin
    #1 a = 1;
    #1 a = 2;
    #1 $finish;
  end
endmodule
"#,
    )]);
    let output = design.run(&["--settle-limit", "1", "top.sv"]);
    contains_lines(&output, &["T|fail|1|1", "T|fail|2|2"]);
}

/// §10.11
#[test]
fn net_alias_bit_overlays_preserve_all_drivers() {
    let design = Design::new(&[
        (
            "concat.sv",
            r#"module top;
  wire [3:0] a,b,c;
  alias a[0]=b[0];
  assign {c,a}=8'hf1;
  initial #1 $display("c=%b a=%b b=%b",c,a,b);
endmodule
"#,
        ),
        (
            "extend.sv",
            r#"module top;
  wire [3:0] a,b;
  alias a[0]=b[0];
  assign a=1'b1;
  initial #1 $display("a=%b b=%b",a,b);
endmodule
"#,
        ),
        (
            "instance.sv",
            r#"module child;
  wire [3:0] p,q;
  alias p[0]=q[0];
  assign p=4'b0001;
endmodule
module top;
  child u();
  initial #1 $display("p=%b q=%b",u.p,u.q);
endmodule
"#,
        ),
        (
            "nonzero_range.sv",
            r#"module top;
  wire [15:8] a;
  wire [7:0] b;
  alias a[8]=b[0];
  assign a=8'b1;
  initial #1 $display("a=%b b=%b",a,b);
endmodule
"#,
        ),
        (
            "parameter.sv",
            r#"module top;
  localparam int K=1;
  wire [3:0] a,b;
  alias a[K]=b[K];
  assign a=4'b0010;
  initial #1 $display("a=%b b=%b",a,b);
endmodule
"#,
        ),
        (
            "wand.sv",
            r#"module top;
  wand [3:0] a,b;
  alias a[0]=b[0];
  assign a=4'b0001;
  assign b=4'b0000;
  initial #1 $display("a=%b b=%b",a,b);
endmodule
"#,
        ),
    ]);
    for (file, line) in [
        ("concat.sv", "c=1111 a=0001 b=zzz1"),
        ("extend.sv", "a=0001 b=zzz1"),
        ("instance.sv", "p=0001 q=zzz1"),
        ("nonzero_range.sv", "a=00000001 b=zzzzzzz1"),
        ("parameter.sv", "a=0010 b=zz1z"),
        ("wand.sv", "a=0000 b=0000"),
    ] {
        contains_lines(&design.run(&["-s", "top", file]), &[line]);
    }
}

/// §6.7.1, §10.3.3
#[test]
fn an_unpacked_net_element_keeps_both_inertial_delays() {
    let design = Design::new(&[(
        "top.sv",
        r#"module top;
  logic a = 0;
  wire #2 w[0:1];
  assign #3 w[0] = a;
  initial begin
    #10 a = 1;
    #4 $display("t14 w0=%b", w[0]);
    #2 $display("t16 w0=%b", w[0]);
  end
endmodule
"#,
    )]);
    contains_lines(&design.run(&["top.sv"]), &["t14 w0=0", "t16 w0=1"]);
}

/// §13.4.3, §26.3
#[test]
fn package_constant_call_uses_lexical_function() {
    let design = Design::new(&[(
        "top.sv",
        r#"package p;
  function automatic int helper(); return 1; endfunction
  function automatic int outer(); return helper() + 10; endfunction
endpackage
module child;
  import p::*;
  function automatic int helper(); return 100; endfunction
  localparam int W = outer();
  initial #1 $display("child W=%0d", W);
endmodule
module top;
  function automatic int helper(); return 100; endfunction
  localparam int W = p::outer();
  child c();
  initial $display("top W=%0d", W);
endmodule
"#,
    )]);
    contains_lines(
        &design.run(&["-s", "top", "top.sv"]),
        &["top W=11", "child W=11"],
    );
}

/// §23.5
#[test]
fn extern_wildcard_headers_resolve_across_files() {
    let design = Design::new(&[
        (
            "a.sv",
            r#"extern module m(input logic a, output logic b);
"#,
        ),
        (
            "b.sv",
            r#"module m(.*);
  assign b = ~a;
endmodule
module top;
  logic a = 0, b;
  m u(.a(a), .b(b));
  initial #1 $display("b=%b", b);
endmodule
"#,
        ),
    ]);
    contains_lines(&design.run(&["-s", "top", "a.sv", "b.sv"]), &["b=1"]);
}

/// §23.3.2.4, §23.4
#[test]
fn nested_module_wildcard_uses_generate_scope() {
    let design = Design::new(&[(
        "top.sv",
        r#"module top;
  module leaf(input logic a, output logic y);
    assign y = ~a;
  endmodule
  logic a = 0;
  logic y;
  if (1) begin : g
    logic a = 1;
    logic y;
    leaf u(.*);
  end
  initial #1 $display("g.y=%b y=%b", g.y, y);
endmodule
"#,
    )]);
    contains_lines(&design.run(&["top.sv"]), &["g.y=0 y=x"]);
}

/// §6.6.7, §11.4.7
#[test]
fn resolver_assignment_in_short_circuit_rhs_is_conditional() {
    let design = Design::new(&[
        (
            "and.sv",
            r#"function static int r(input int d[]);
  int x;
  r = (d[0] != 0) && ((x = 1) != 0);
  return x;
endfunction
nettype int resolved with r;
module top;
  resolved n;
  assign n = 0;
  initial #1 $display("n=%0d", n);
endmodule
"#,
        ),
        (
            "or.sv",
            r#"function static int r(input int d[]);
  int x;
  r = (d[0] == 0) || ((x = 1) != 0);
  return x;
endfunction
nettype int resolved with r;
module top;
  resolved n;
  assign n = 0;
  initial #1 $display("n=%0d", n);
endmodule
"#,
        ),
        (
            "always.sv",
            r#"function static int r(input int d[]);
  int x;
  x = 1;
  return x;
endfunction
nettype int resolved with r;
module top;
  resolved n;
  assign n = 1;
  initial #1 $display("n=%0d", n);
endmodule
"#,
        ),
    ]);
    for file in ["and.sv", "or.sv"] {
        let output = assert_output(design.command(&[file]).output().unwrap(), false);
        assert!(output.contains("before writing it"), "{output}");
    }
    contains_lines(&design.run(&["always.sv"]), &["n=1"]);
}
