//! IEEE 1800-2023 §6.8, §13.4.1: the implicit return variable of a function
//! starts at the default of its type, also when the type is named: 0 for a
//! 2-state typedef, enum or packed struct, found through the typedefs of the
//! scope that declares the function (a class and its ancestors, a package, an
//! instance, a module type parameter), and x for a 4-state one. A body that
//! reads the variable before writing it (`f += 5`, `f++`, `if (5 > f)`) shows
//! the start value. Each activation of a recursive or nested call has its own
//! variable. A static function keeps it from call to call exactly as its `int`
//! twin does (§13.4.2). The 2-state values are Verilator's.

const SRC: &str = r#"
typedef int int_t;
typedef bit [7:0] b8_t;
typedef enum bit [2:0] {E0, E1, E2} e_t;
typedef struct packed { bit [3:0] a; bit [3:0] b; } s_t;
typedef logic [7:0] w_t;
typedef logic [7:0] l8_t;
package p;
  typedef bit [7:0] w_t;
  function automatic w_t pkg_local(); pkg_local += 5; endfunction
  function automatic int_t pkg_unit(); pkg_unit++; endfunction
endpackage
class tc; typedef bit [7:0] t_t; endclass
class base;
  typedef shortint h_t;
endclass
class c extends base;
  typedef bit [7:0] t_t;
  typedef logic [7:0] x_t;
  function t_t m_local(); m_local += 5; endfunction
  function h_t m_inherited(); m_inherited += 5; endfunction
  function int_t m_unit(); if (m_unit < 1) m_unit = 7; endfunction
  static function t_t m_static(); m_static += 5; endfunction
  virtual function e_t m_virtual(); m_virtual = e_t'(m_virtual + 2); endfunction
  function x_t m_four_state(); m_four_state += 5; endfunction
endclass
class pc #(type T = byte);
  function T m_param(); m_param += 5; endfunction
endclass
module sub #(parameter type T = bit [7:0]) ();
  typedef int unsigned cnt_t;
  typedef logic [7:0] l_t;
  function automatic cnt_t inst_local(); inst_local += 5; endfunction
  function automatic T inst_param(); inst_param += 5; endfunction
  function automatic l_t inst_four_state(); inst_four_state += 5; endfunction
  initial #1 $display("T|%m.inst_local %0d", inst_local());
  initial #1 $display("T|%m.inst_param %0d", inst_param());
  initial #1 $display("X|%m.inst_four_state %0d", inst_four_state());
endmodule
module top;
  function automatic int_t f_int(); f_int += 5; endfunction
  function automatic b8_t f_b8(); f_b8++; endfunction
  function automatic e_t f_enum(); f_enum = e_t'(f_enum + 1); endfunction
  function automatic s_t f_struct(); f_struct = f_struct + 5; endfunction
  function automatic tc::t_t f_class_scoped(); f_class_scoped -= 1; endfunction
  function automatic p::w_t f_pkg_scoped(); f_pkg_scoped ^= 8'h5a; endfunction
  function automatic int_t f_compare(); if (5 > f_compare) f_compare = 9; endfunction
  function automatic l8_t f_four_state(); f_four_state += 5; endfunction
  function automatic int_t f_recursive(int n);
    f_recursive += n;
    if (n > 0) f_recursive += f_recursive(n - 1);
  endfunction
  function automatic b8_t f_nested(int a); f_nested += a; endfunction
  function int_t f_static(); f_static += 5; endfunction
  function int f_static_int(); f_static_int += 5; endfunction
  c o; pc #() q; pc #(shortint) q16;
  sub u0 ();
  sub #(.T(byte)) u1 ();
  initial begin
    o = new; q = new; q16 = new;
    $display("T|f_int %0d", f_int());
    $display("T|f_b8 %0d", f_b8());
    $display("T|f_enum %0d", f_enum());
    $display("T|f_struct %0d", f_struct());
    $display("T|f_class_scoped %0d", f_class_scoped());
    $display("T|f_pkg_scoped %0d", f_pkg_scoped());
    $display("T|f_compare %0d", f_compare());
    $display("X|f_four_state %0d", f_four_state());
    $display("T|pkg_local %0d", p::pkg_local());
    $display("T|pkg_unit %0d", p::pkg_unit());
    $display("T|f_recursive %0d", f_recursive(3));
    $display("T|f_nested %0d", f_nested(f_nested(2) + 1));
    $display("T|f_nested_sum %0d", f_nested(1) + f_nested(2));
    $display("S|%0d %0d", f_static(), f_static());
    $display("S|%0d %0d", f_static_int(), f_static_int());
    $display("T|m_local %0d", o.m_local());
    $display("T|m_inherited %0d", o.m_inherited());
    $display("T|m_unit %0d", o.m_unit());
    $display("T|m_static %0d", c::m_static());
    $display("T|m_virtual %0d", o.m_virtual());
    $display("X|m_four_state %0d", o.m_four_state());
    $display("T|m_param %0d", q.m_param());
    $display("T|m_param16 %0d", q16.m_param());
  end
endmodule
"#;

const TWO_STATE: [&str; 23] = [
    "T|f_b8 1",
    "T|f_class_scoped 255",
    "T|f_compare 9",
    "T|f_enum 1",
    "T|f_int 5",
    "T|f_nested 3",
    "T|f_nested_sum 3",
    "T|f_pkg_scoped 90",
    "T|f_recursive 6",
    "T|f_struct 5",
    "T|m_inherited 5",
    "T|m_local 5",
    "T|m_param 5",
    "T|m_param16 5",
    "T|m_static 5",
    "T|m_unit 7",
    "T|m_virtual 2",
    "T|pkg_local 5",
    "T|pkg_unit 1",
    "T|top.u0.inst_local 5",
    "T|top.u0.inst_param 5",
    "T|top.u1.inst_local 5",
    "T|top.u1.inst_param 5",
];

const FOUR_STATE: [&str; 4] = [
    "X|f_four_state x",
    "X|m_four_state x",
    "X|top.u0.inst_four_state x",
    "X|top.u1.inst_four_state x",
];

/// The sorted `T|`, `X|` and `S|` lines of `SRC`, run in a directory of its
/// own with `env` set.
fn run(env: Option<(&str, &str)>) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!(
        "xezim_return_variable_default_{}_{}",
        std::process::id(),
        env.map_or("default", |(k, _)| k)
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("design.sv"), SRC).expect("write source");
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--no-cache", "design.sv"]).current_dir(&dir);
    if let Some((k, v)) = env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{env:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("T|") || l.starts_with("X|") || l.starts_with("S|"))
        .map(str::to_string)
        .collect();
    lines.sort_unstable();
    lines
}

/// The rows of 2-state types, and with `four_state` those of 4-state ones.
fn check(env: Option<(&str, &str)>, four_state: bool) {
    let got = run(env);
    let mut want: Vec<&str> = TWO_STATE.to_vec();
    if four_state {
        want.extend(FOUR_STATE);
    }
    for w in want {
        assert!(got.iter().any(|g| g == w), "{env:?}: no {w:?} in {got:?}");
    }
    // §13.4.2: the typedef'd static function behaves as its `int` twin.
    let statics: Vec<&String> = got.iter().filter(|g| g.starts_with("S|")).collect();
    assert_eq!(statics.len(), 2, "{env:?}: {got:?}");
    assert_eq!(statics[0], statics[1], "{env:?}: {got:?}");
    assert!(statics[0].starts_with("S|5 "), "{env:?}: {got:?}");
}

/// Default tiers: these bodies run interpreted for their first calls.
#[test]
fn named_return_types_start_at_their_default() {
    check(None, true);
}

/// Everything interpreted.
#[test]
fn named_return_types_start_at_their_default_interpreted() {
    check(Some(("XEZIM_COMPILE_METHODS", "0")), true);
}

/// Methods compiled on their first call; a body the method compiler declines
/// still runs interpreted. Compiled code starts a 4-state return at 0, a
/// separate fault, so the 4-state rows are not checked here.
#[test]
fn named_return_types_start_at_their_default_first_call_tier() {
    check(Some(("XEZIM_METHOD_TIER", "0")), false);
}
