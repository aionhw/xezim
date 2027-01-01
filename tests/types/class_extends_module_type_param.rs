//! §6.20.3, §8.13, §23.10: a class of a module can extend a type parameter of
//! the module, which each instance binds to its own class.
use xezim::simulate;

fn output(source: &str) -> Vec<String> {
    let sim = simulate(source, 100).unwrap_or_else(|e| panic!("{e}\n{source}"));
    sim.output.iter().map(|o| o.message.clone()).collect()
}

const CLASSES: &str = "
class base; int k = 7; virtual function int f(); return 42; endfunction endclass
class other; int k = 8; virtual function int f(); return 43; endfunction endclass
class sized #(type I = int); I k = '1; function int f(); return $bits(I); endfunction endclass
";
const SHOW: &str = "initial begin c h; h = new; $display(\"%0d %0d %0d\", h.k, h.f(), h.own); end";

#[test]
fn each_instance_extends_its_own_type() {
    let out = output(&format!(
        "{CLASSES}
module sub #(type T = base, int ID = 1); class c extends T; int own = 3; endclass
  initial begin c h; #ID h = new; $display(\"%0d %0d %0d\", h.k, h.f(), h.own); end
endmodule
module top; sub a(); sub #(other, 2) b(); endmodule"
    ));
    assert_eq!(out, ["7 42 3", "8 43 3"]);
}

#[test]
fn the_type_can_be_a_specialization() {
    let out = output(&format!(
        "{CLASSES}
module sub #(type T = base); class c extends T; int own = 3; endclass {SHOW} endmodule
module top; sub #(sized #(bit [3:0])) u(); endmodule"
    ));
    assert_eq!(out, ["15 4 3"]);
}

#[test]
fn the_top_module_and_a_nested_level_bind_the_type() {
    let out = output(&format!(
        "{CLASSES}
module top #(type T = base); class c extends T; int own = 3; endclass {SHOW} endmodule"
    ));
    assert_eq!(out, ["7 42 3"]);
    let out = output(&format!(
        "{CLASSES}
module sub #(type T = base); class c extends T; int own = 3; endclass {SHOW} endmodule
module mid #(type U = base); sub #(U) s(); endmodule
module top; mid #(other) m(); endmodule"
    ));
    assert_eq!(out, ["8 43 3"]);
}

#[test]
fn a_parameter_of_the_class_hides_that_of_the_module() {
    let out = output(&format!(
        "{CLASSES}
module sub #(type T = base); class g #(type T = base) extends T; int own = 3; endclass
  typedef g #(other) c; {SHOW} endmodule
module top; sub #(base) u(); endmodule"
    ));
    assert_eq!(out, ["8 43 3"]);
}

#[test]
fn a_constraint_reads_members_of_the_type() {
    let out = output(
        "class base; rand bit [7:0] a; endclass
module sub #(type T = int); class c extends T; constraint k {a == 5;} endclass
  initial begin c h; bit ok; h = new; ok = h.randomize(); $display(\"%0d %0d\", ok, h.a); end endmodule
module top; sub #(base) u(); endmodule",
    );
    assert_eq!(out, ["1 5"]);
}
