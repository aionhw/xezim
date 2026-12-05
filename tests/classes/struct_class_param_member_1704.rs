//! IEEE 1800-2023 §8.25, §6.20.3, §10.9 (#1704): member projection off
//! struct- and union-typed class value parameters, class localparams,
//! assignment-pattern specialization actuals, typedef aliases, inherited
//! parameters, and parameterless static-function struct returns.
//! Expected values verified against the reference simulator.
use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulate")
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

#[test]
fn struct_class_param_defaults_overrides_aliases_and_localparams() {
    let src = r#"
package cfg_pkg;
  typedef struct packed {
    logic [7:0] a;
    logic [15:0] b;
  } cfg_t;
  localparam cfg_t DEF_CFG = '{a: 8'h12, b: 16'h3456};
endpackage
class box #(cfg_pkg::cfg_t Cfg = cfg_pkg::DEF_CFG);
  localparam cfg_pkg::cfg_t LP = '{a: 8'h77, b: 16'h8899};
  function int get_a(); return Cfg.a; endfunction
  function int get_b(); return Cfg.b; endfunction
  function int get_this_a(); return this.Cfg.a; endfunction
  function int get_lp_b(); return LP.b; endfunction
endclass
class child #(cfg_pkg::cfg_t Cfg = '{a: 8'hAA, b: 16'hBBCC}) extends box #(Cfg);
endclass
typedef box #('{a: 8'h55, b: 16'h6677}) custom_box_t;
module top;
  box #() b0;
  custom_box_t b1;
  child #() c0;
  initial begin
    b0 = new;
    b1 = new;
    c0 = new;
    $display("DEF %h %h %h %h", box#()::Cfg.a, box#()::Cfg.b, b0.get_a(), b0.get_lp_b());
    $display("CUSTOM %h %h %h %h", custom_box_t::Cfg.a, custom_box_t::Cfg.b, b1.get_a(), b1.get_this_a());
    $display("CHILD %h %h %h", child#()::Cfg.a, child#()::Cfg.b, c0.get_b());
    $display("LP %h %h", box#()::LP.a, box#()::LP.b);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        lines(src),
        vec![
            "DEF 12 3456 00000012 00008899",
            "CUSTOM 55 6677 00000055 00000055",
            "CHILD aa bbcc 0000bbcc",
            "LP 77 8899",
        ]
    );
}

#[test]
fn nested_struct_union_and_static_fn_class_param_members() {
    let src = r#"
typedef struct packed {
  logic signed [7:0] s;
  logic [7:0] u;
} inner_t;
typedef struct packed {
  inner_t in;
  logic [15:0] tag;
} outer_t;
typedef union packed {
  logic [15:0] raw;
  struct packed { logic [7:0] hi; logic [7:0] lo; } parts;
} u16_t;
class holder #(
  parameter outer_t O = '{in: '{s: -8'sd5, u: 8'hA3}, tag: 16'hBEEF},
  parameter u16_t U = 16'hCAFE
);
  static function outer_t get_o(); return O; endfunction
  function int get_s(); return O.in.s; endfunction
  function int get_u(); return O.in.u; endfunction
  function int get_hi(); return U.parts.hi; endfunction
  function int get_lo(); return U.parts.lo; endfunction
endclass
module top;
  holder #() h;
  initial begin
    h = new;
    $display("NEST %0d %h %h", holder#()::O.in.s, holder#()::O.in.u, holder#()::O.tag);
    $display("METH %0d %h %h %h", h.get_s(), h.get_u(), h.get_hi(), h.get_lo());
    $display("UNION %h %h %h", holder#()::U.raw, holder#()::U.parts.hi, holder#()::U.parts.lo);
    $display("STATFN %0d %h", holder#()::get_o().in.s, holder#()::get_o().tag);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        lines(src),
        vec![
            "NEST -5 a3 beef",
            "METH -5 000000a3 000000ca 000000fe",
            "UNION cafe ca fe",
            "STATFN -5 beef",
        ]
    );
}
