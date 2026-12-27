//! IEEE 1800-2023 §6.8, §13.4.1: the start value of a named return type
//! when the same type name has a 2-state declaration in one scope and a
//! 4-state one in another. The name resolves where the LRM looks it up
//! (§3.13, §8.13, §26.3): a class's own and inherited typedefs, then the
//! package or compilation unit around the class; a package subroutine's
//! package; a struct's member types and an enum's base where the struct or
//! enum is declared. Design A declares the names 4-state in `$unit` and
//! 2-state in the package, the class and the module; design B swaps every
//! state. A third design declares the same names in sibling scopes, so
//! no answer may carry over from one scope to another. Two more name a
//! class's typedef as `C::t` where something besides class `C` declares a
//! type `C` too, which keeps the start value x. The last returns bare names
//! from classes and a module nested in a module that declares them, as the
//! compilation unit does. Each body compares its return variable with 0
//! first: a 2-state start takes the first branch (the value Verilator
//! gives), an x start the `else` branch (§12.4).

/// `{U}` is the state of the `$unit` typedefs, `{O}` that of the others.
const SRC: &str = r#"
typedef {U} [7:0] w_t;
typedef {U} [3:0] n_t;
typedef enum n_t {UE0, UE1, UE2} ue_t;
package p;
  typedef {O} [7:0] w_t;
  typedef {O} [3:0] n_t;
  typedef struct packed { n_t a; n_t b; } ps_t;
  typedef enum n_t {PE0, PE1, PE2} pe_t;
  class C;
    function w_t m(); if (m == 0) m = 9; else m = 10; endfunction
    function pe_t m_pe(); if (m_pe == pe_t'(0)) m_pe = pe_t'(2); else m_pe = pe_t'(1); endfunction
  endclass
  class B; typedef w_t b_t; endclass
  function automatic w_t pf(); if (pf == 0) pf = 9; else pf = 10; endfunction
endpackage
class U extends p::B;
  typedef {O} [3:0] n_t;
  typedef struct packed { n_t a; n_t b; } ls_t;
  typedef enum n_t {LE0, LE1, LE2} le_t;
  typedef struct packed { w_t a; } us_t;
  function b_t m_inherited(); if (m_inherited == 0) m_inherited = 9; else m_inherited = 10; endfunction
  function w_t m_unit(); if (m_unit == 0) m_unit = 9; else m_unit = 10; endfunction
  function p::ps_t m_pkg_struct(); if (m_pkg_struct == 0) m_pkg_struct = 9; else m_pkg_struct = 10; endfunction
  function ls_t m_struct_members(); if (m_struct_members == 0) m_struct_members = 9; else m_struct_members = 10; endfunction
  function le_t m_enum_base(); if (m_enum_base == le_t'(0)) m_enum_base = le_t'(2); else m_enum_base = le_t'(1); endfunction
  function us_t m_struct_unit_member(); if (m_struct_unit_member == 0) m_struct_unit_member = 9; else m_struct_unit_member = 10; endfunction
  function ue_t m_unit_enum(); if (m_unit_enum == ue_t'(0)) m_unit_enum = ue_t'(2); else m_unit_enum = ue_t'(1); endfunction
endclass
module sub;
  typedef enum n_t {SE0, SE1, SE2} se_t;
  function automatic se_t f_enum_unit_base(); if (f_enum_unit_base == se_t'(0)) f_enum_unit_base = se_t'(2); else f_enum_unit_base = se_t'(1); endfunction
  initial #1 $display("R|inst_enum_unit_base %0d", f_enum_unit_base());
endmodule
module top;
  typedef {O} [7:0] w_t;
  typedef {O} [3:0] n_t;
  function automatic p::ps_t f_pkg_struct(); if (f_pkg_struct == 0) f_pkg_struct = 9; else f_pkg_struct = 10; endfunction
  function automatic ue_t f_unit_enum(); if (f_unit_enum == ue_t'(0)) f_unit_enum = ue_t'(2); else f_unit_enum = ue_t'(1); endfunction
  p::C c; U u;
  sub u0 ();
  initial begin
    c = new; u = new;
    $display("R|pkg_class %0d", c.m());
    $display("R|pkg_class_enum %0d", c.m_pe());
    $display("R|pkg_function %0d", p::pf());
    $display("R|inherited %0d", u.m_inherited());
    $display("R|unit_class %0d", u.m_unit());
    $display("R|pkg_struct %0d", u.m_pkg_struct());
    $display("R|struct_members %0d", u.m_struct_members());
    $display("R|enum_base %0d", u.m_enum_base());
    $display("R|struct_unit_member %0d", u.m_struct_unit_member());
    $display("R|unit_enum %0d", u.m_unit_enum());
    $display("R|module_pkg_struct %0d", f_pkg_struct());
    $display("R|module_unit_enum %0d", f_unit_enum());
  end
endmodule

"#;

/// Rows of design A (`$unit` 4-state), each with whether its type is
/// 4-state.
const ROWS_A: [(&str, bool); 13] = [
    ("R|pkg_class 9", false),
    ("R|pkg_class_enum 2", false),
    ("R|pkg_function 9", false),
    ("R|inherited 9", false),
    ("R|unit_class 10", true),
    ("R|pkg_struct 9", false),
    ("R|struct_members 9", false),
    ("R|enum_base 2", false),
    ("R|struct_unit_member 10", true),
    ("R|unit_enum 1", true),
    ("R|module_pkg_struct 9", false),
    ("R|module_unit_enum 1", true),
    ("R|inst_enum_unit_base 1", true),
];

/// Rows of design B (`$unit` 2-state). The module's own typedefs hide the
/// `$unit` ones there, so its `$unit` enum rows are not checked: the start
/// value of a name whose declarations disagree stays x.
const ROWS_B: [(&str, bool); 11] = [
    ("R|pkg_class 10", true),
    ("R|pkg_class_enum 1", true),
    ("R|pkg_function 10", true),
    ("R|inherited 10", true),
    ("R|unit_class 9", false),
    ("R|pkg_struct 10", true),
    ("R|struct_members 10", true),
    ("R|enum_base 1", true),
    ("R|struct_unit_member 9", false),
    ("R|unit_enum 2", false),
    ("R|module_pkg_struct 10", true),
];

/// The same names declared with different states in sibling scopes: two
/// classes, two packages with a function and a class each, two
/// specializations of one class and two instances of one module, each
/// returning its type parameter and a typedef of it. `// order 1` calls the
/// 2-state one of each pair first, `// order 2` the 4-state one; the run is
/// repeated with the two blocks swapped. A 2-state row reads 9, a 4-state
/// one 10.
const SRC_SIBLINGS: &str = r#"
package pa; typedef bit [7:0] n_t;
  function automatic n_t pf(); if (pf == 0) pf = 9; else pf = 10; endfunction
  class pc; function n_t f(); if (f == 0) f = 9; else f = 10; endfunction endclass
endpackage
package pb; typedef logic [7:0] n_t;
  function automatic n_t pf(); if (pf == 0) pf = 9; else pf = 10; endfunction
  class pc2; function n_t f(); if (f == 0) f = 9; else f = 10; endfunction endclass
endpackage
class ca; typedef bit [7:0] n_t; function n_t f(); if (f == 0) f = 9; else f = 10; endfunction endclass
class cb; typedef logic [7:0] n_t; function n_t f(); if (f == 0) f = 9; else f = 10; endfunction endclass
class cp #(type T = int);
  typedef T t_t;
  function T f(); if (f == 0) f = 9; else f = 10; endfunction
  function t_t g(); if (g == 0) g = 9; else g = 10; endfunction
endclass
module m #(parameter type T = int) ();
  typedef T t_t;
  function automatic T f(); if (f == 0) f = 9; else f = 10; endfunction
  function automatic t_t g(); if (g == 0) g = 9; else g = 10; endfunction
endmodule
module top;
  ca a; cb b; pa::pc xa; pb::pc2 xb; cp #(int) si; cp #(integer) sl;
  m #(.T(int)) ui (); m #(.T(integer)) ul ();
  initial begin
    a = new; b = new; xa = new; xb = new; si = new; sl = new;
    // order 1
    $display("R|1.class_bit %0d", a.f()); $display("R|1.class_logic %0d", b.f());
    $display("R|1.pkg_bit %0d", pa::pf()); $display("R|1.pkg_logic %0d", pb::pf());
    $display("R|1.pkgclass_bit %0d", xa.f()); $display("R|1.pkgclass_logic %0d", xb.f());
    $display("R|1.spec_int_T %0d", si.f()); $display("R|1.spec_integer_T %0d", sl.f());
    $display("R|1.spec_int_typedef %0d", si.g()); $display("R|1.spec_integer_typedef %0d", sl.g());
    $display("R|1.inst_int_T %0d", ui.f()); $display("R|1.inst_integer_T %0d", ul.f());
    $display("R|1.inst_int_typedef %0d", ui.g()); $display("R|1.inst_integer_typedef %0d", ul.g());
    // order 2
    $display("R|2.class_logic %0d", b.f()); $display("R|2.class_bit %0d", a.f());
    $display("R|2.pkg_logic %0d", pb::pf()); $display("R|2.pkg_bit %0d", pa::pf());
    $display("R|2.pkgclass_logic %0d", xb.f()); $display("R|2.pkgclass_bit %0d", xa.f());
    $display("R|2.spec_integer_T %0d", sl.f()); $display("R|2.spec_int_T %0d", si.f());
    $display("R|2.spec_integer_typedef %0d", sl.g()); $display("R|2.spec_int_typedef %0d", si.g());
    $display("R|2.inst_integer_T %0d", ul.f()); $display("R|2.inst_int_T %0d", ui.f());
    $display("R|2.inst_integer_typedef %0d", ul.g()); $display("R|2.inst_int_typedef %0d", ui.g());
  end
endmodule
"#;

/// Rows of `SRC_SIBLINGS`, each with whether its type is 4-state.
const ROWS_SIBLINGS: [(&str, bool); 14] = [
    ("class_bit", false),
    ("class_logic", true),
    ("pkg_bit", false),
    ("pkg_logic", true),
    ("pkgclass_bit", false),
    ("pkgclass_logic", true),
    ("spec_int_T", false),
    ("spec_integer_T", true),
    ("spec_int_typedef", false),
    ("spec_integer_typedef", true),
    ("inst_int_T", false),
    ("inst_integer_T", true),
    ("inst_int_typedef", false),
    ("inst_integer_typedef", true),
];

/// §8.25, §6.20.3: a type parameter named like a class hides the class, and
/// the tables do not say which scopes see which declaration of `T`, so
/// `T::n_t` keeps the start value x wherever something besides class `T`
/// declares a type `T`: in a class (`E`), a derived class (`D`), a class
/// nested in a parameterized one (`O#(..)::I`), a module instance (`m`), a
/// generate block in it, a for-generate block, a module nested in it
/// (§23.4), a class declared in it, an interface, a program, the top
/// module, a child instance of a module with a `T` but none of its own
/// (§23.9), a class declared in that child, a package, the compilation unit
/// and instances that pass `T` on (`m #(T)`), one in a generate block.
/// `A::n_t` and `B::n_t`, which nothing else declares, name the typedefs of
/// classes `A` and `B`. `{T}`, `{A}` and `{B}` are the states of the
/// typedefs of classes `T`, `A` and `B`.
const SRC_TPARAM: &str = r#"
class A; typedef {A} [7:0] n_t; endclass
class B; typedef {B} [7:0] n_t; endclass
class T; typedef {T} [7:0] n_t; endclass
class E #(type T = A);
  function T::n_t m(); if (m == 0) m = 9; else m = 10; endfunction
endclass
class D #(type T = A) extends T;
  function n_t m(); if (m == 0) m = 9; else m = 10; endfunction
endclass
class O #(type T = A);
  class I;
    function T::n_t m(); if (m == 0) m = 9; else m = 10; endfunction
  endclass
endclass
function automatic T::n_t uf(); if (uf == 0) uf = 9; else uf = 10; endfunction
package pk;
  function automatic T::n_t f(); if (f == 0) f = 9; else f = 10; endfunction
endpackage
interface ifc #(type T = A) ();
  function automatic T::n_t f(); if (f == 0) f = 9; else f = 10; endfunction
endinterface
program prg #(type T = A) ();
  function automatic T::n_t f(); if (f == 0) f = 9; else f = 10; endfunction
  initial #2 begin
    $display("R|1.program_B %0d", f()); $display("R|2.program_B %0d", f());
  end
endprogram
module kid ();
  function automatic T::n_t f(); if (f == 0) f = 9; else f = 10; endfunction
  class KK; function T::n_t f(); if (f == 0) f = 9; else f = 10; endfunction endclass
  KK kk = new;
endmodule
module m #(type T = A) ();
  function automatic T::n_t f(); if (f == 0) f = 9; else f = 10; endfunction
  if (1) begin : g
    function automatic T::n_t f(); if (f == 0) f = 9; else f = 10; endfunction
  end
  for (genvar i = 0; i < 2; i++) begin : fg
    function automatic T::n_t f(); if (f == 0) f = 9; else f = 10; endfunction
  end
  module nest ();
    function automatic T::n_t f(); if (f == 0) f = 9; else f = 10; endfunction
    class NK; function T::n_t f(); if (f == 0) f = 9; else f = 10; endfunction endclass
    NK nk = new;
  endmodule
  class MK; function T::n_t f(); if (f == 0) f = 9; else f = 10; endfunction endclass
  MK mk = new;
  nest un ();
  kid uk ();
endmodule
module pass #(type T = A) ();
  m #(T) pm ();
  if (1) begin : g
    m #(T) gm ();
  end
endmodule
module host ();
  m #(T) hm ();
  pass #(T) hp ();
endmodule
module top #(type T = B);
  function automatic T::n_t f(); if (f == 0) f = 9; else f = 10; endfunction
  function automatic A::n_t fa(); if (fa == 0) fa = 9; else fa = 10; endfunction
  E #(A) ea; E #(B) eb; D #(A) da; D #(B) db; O#(A)::I ia; O#(B)::I ib;
  class TK;
    function T::n_t f(); if (f == 0) f = 9; else f = 10; endfunction
    function B::n_t fb(); if (fb == 0) fb = 9; else fb = 10; endfunction
  endclass
  TK tk = new;
  m #(A) ma (); m #(.T(B)) mb (); ifc #(B) ui (); prg #(B) up (); kid uk ();
  host uh (); pass #(B) pb ();
  initial begin
    ea = new; eb = new; da = new; db = new; ia = new; ib = new;
    // order 1
    $display("R|1.scope_A %0d", ea.m()); $display("R|1.scope_B %0d", eb.m());
    $display("R|1.extends_A %0d", da.m()); $display("R|1.extends_B %0d", db.m());
    $display("R|1.nested_A %0d", ia.m()); $display("R|1.nested_B %0d", ib.m());
    $display("R|1.module_A %0d", ma.f()); $display("R|1.module_B %0d", mb.f());
    $display("R|1.generate_A %0d", ma.g.f()); $display("R|1.generate_B %0d", mb.g.f());
    $display("R|1.for_generate_A %0d", ma.fg[1].f());
    $display("R|1.for_generate_B %0d", mb.fg[1].f());
    $display("R|1.nested_module_A %0d", ma.un.f()); $display("R|1.nested_module_B %0d", mb.un.f());
    $display("R|1.interface_B %0d", ui.f()); $display("R|1.top_B %0d", f());
    $display("R|1.child_A %0d", ma.uk.f()); $display("R|1.child_B %0d", mb.uk.f());
    $display("R|1.child_top %0d", uk.f()); $display("R|1.package %0d", pk::f());
    $display("R|1.unit %0d", uf());
    $display("R|1.class_module_A %0d", ma.mk.f()); $display("R|1.class_module_B %0d", mb.mk.f());
    $display("R|1.class_top_B %0d", tk.f()); $display("R|1.class_child %0d", uk.kk.f());
    $display("R|1.class_nested_module_A %0d", ma.un.nk.f());
    $display("R|1.class_nested_module_B %0d", mb.un.nk.f());
    $display("R|1.module_class_T %0d", uh.hm.f());
    $display("R|1.pass_class_T %0d", uh.hp.pm.f());
    $display("R|1.pass_generate_class_T %0d", uh.hp.g.gm.f());
    $display("R|1.pass_B %0d", pb.pm.f()); $display("R|1.pass_generate_B %0d", pb.g.gm.f());
    $display("R|1.class_A %0d", fa()); $display("R|1.class_method_B %0d", tk.fb());
    // order 2
    $display("R|2.scope_B %0d", eb.m()); $display("R|2.scope_A %0d", ea.m());
    $display("R|2.extends_B %0d", db.m()); $display("R|2.extends_A %0d", da.m());
    $display("R|2.nested_B %0d", ib.m()); $display("R|2.nested_A %0d", ia.m());
    $display("R|2.module_B %0d", mb.f()); $display("R|2.module_A %0d", ma.f());
    $display("R|2.generate_B %0d", mb.g.f()); $display("R|2.generate_A %0d", ma.g.f());
    $display("R|2.for_generate_B %0d", mb.fg[1].f());
    $display("R|2.for_generate_A %0d", ma.fg[1].f());
    $display("R|2.nested_module_B %0d", mb.un.f()); $display("R|2.nested_module_A %0d", ma.un.f());
    $display("R|2.interface_B %0d", ui.f()); $display("R|2.top_B %0d", f());
    $display("R|2.child_B %0d", mb.uk.f()); $display("R|2.child_A %0d", ma.uk.f());
    $display("R|2.child_top %0d", uk.f()); $display("R|2.package %0d", pk::f());
    $display("R|2.unit %0d", uf());
    $display("R|2.class_module_B %0d", mb.mk.f()); $display("R|2.class_module_A %0d", ma.mk.f());
    $display("R|2.class_top_B %0d", tk.f()); $display("R|2.class_child %0d", uk.kk.f());
    $display("R|2.class_nested_module_B %0d", mb.un.nk.f());
    $display("R|2.class_nested_module_A %0d", ma.un.nk.f());
    $display("R|2.module_class_T %0d", uh.hm.f());
    $display("R|2.pass_generate_class_T %0d", uh.hp.g.gm.f());
    $display("R|2.pass_class_T %0d", uh.hp.pm.f());
    $display("R|2.pass_generate_B %0d", pb.g.gm.f()); $display("R|2.pass_B %0d", pb.pm.f());
    $display("R|2.class_method_B %0d", tk.fb()); $display("R|2.class_A %0d", fa());
  end
endmodule
"#;

/// The states of `T`, `A` and `B` in each design of `SRC_TPARAM`.
const TPARAM_DESIGNS: [(&str, &str, &str); 3] = [
    ("bit", "logic", "logic"),
    ("logic", "bit", "logic"),
    ("logic", "logic", "bit"),
];

/// Rows of `SRC_TPARAM` (after `R|<order>.`), the class whose `n_t` each
/// returns, and whether the start value is decided. An undecided row keeps
/// x, so only the rows of a 4-state type are checked.
const TPARAM_ROWS: [(&str, &str, bool); 35] = [
    ("scope_A", "A", false),
    ("scope_B", "B", false),
    ("extends_A", "A", false),
    ("extends_B", "B", false),
    ("nested_A", "A", false),
    ("nested_B", "B", false),
    ("module_A", "A", false),
    ("module_B", "B", false),
    ("generate_A", "A", false),
    ("generate_B", "B", false),
    ("for_generate_A", "A", false),
    ("for_generate_B", "B", false),
    ("nested_module_A", "A", false),
    ("nested_module_B", "B", false),
    ("interface_B", "B", false),
    ("program_B", "B", false),
    ("top_B", "B", false),
    ("child_A", "T", false),
    ("child_B", "T", false),
    ("child_top", "T", false),
    ("package", "T", false),
    ("unit", "T", false),
    ("class_module_A", "A", false),
    ("class_module_B", "B", false),
    ("class_top_B", "B", false),
    ("class_child", "T", false),
    ("class_nested_module_A", "A", false),
    ("class_nested_module_B", "B", false),
    ("module_class_T", "T", false),
    ("pass_class_T", "T", false),
    ("pass_generate_class_T", "T", false),
    ("pass_B", "B", false),
    ("pass_generate_B", "B", false),
    ("class_A", "A", true),
    ("class_method_B", "B", true),
];

/// §3.13, §23.9, §26.3: a typedef named like a class in a module, a package
/// or a class, a module type parameter bound to such a name, and an import
/// of a package's typedef named like a class leave `C::t` with the start
/// value x: the tables do not say which scopes see those declarations, so
/// only the rows of a 4-state type are checked. `{C}` is the state of the
/// typedefs of classes `M`, `K` and `L`, `{Z}` that of class `Z`, which the
/// other declarations stand for.
const SRC_BARE: &str = r#"
class Z; typedef {Z} [7:0] n_t; endclass
class M; typedef {C} [7:0] n_t; endclass
class K; typedef {C} [7:0] n_t; endclass
class L; typedef {C} [7:0] n_t; endclass
package bp; typedef Z K; endpackage
class X; typedef Z L; endclass
module bsub (); typedef Z M; typedef M m2_t; endmodule
module bleaf #(type M = Z, type L = Z, type K = Z) ();
  function automatic M::n_t fm(); if (fm == 0) fm = 9; else fm = 10; endfunction
  function automatic L::n_t fl(); if (fl == 0) fl = 9; else fl = 10; endfunction
  function automatic K::n_t fk(); if (fk == 0) fk = 9; else fk = 10; endfunction
endmodule
module bwild ();
  import bp::*;
  function automatic K::n_t f(); if (f == 0) f = 9; else f = 10; endfunction
  class WK; function K::n_t f(); if (f == 0) f = 9; else f = 10; endfunction endclass
  WK wk = new;
endmodule
module bexpl ();
  import bp::K;
  function automatic K::n_t f(); if (f == 0) f = 9; else f = 10; endfunction
endmodule
package bq;
  import bp::*;
  class QK; function K::n_t f(); if (f == 0) f = 9; else f = 10; endfunction endclass
endpackage
module top;
  function automatic M::n_t fm(); if (fm == 0) fm = 9; else fm = 10; endfunction
  function automatic K::n_t fk(); if (fk == 0) fk = 9; else fk = 10; endfunction
  function automatic L::n_t fl(); if (fl == 0) fl = 9; else fl = 10; endfunction
  bsub bs ();
  bleaf #(.M(M)) bm (); bleaf #(.L(L)) bl (); bleaf #(.L(X::L)) bx (); bleaf #(.K(bp::K)) bk ();
  bwild bw (); bexpl be ();
  bq::QK qk = new;
  initial begin
    $display("R|bare_module %0d", fm()); $display("R|bare_package %0d", fk());
    $display("R|bare_class %0d", fl());
    $display("R|binding_module %0d", bm.fm()); $display("R|binding_class %0d", bl.fl());
    $display("R|binding_class_scoped %0d", bx.fl());
    $display("R|binding_package_scoped %0d", bk.fk());
    $display("R|import_wildcard %0d", bw.f()); $display("R|import_explicit %0d", be.f());
    $display("R|import_class_module %0d", bw.wk.f());
    $display("R|import_class_package %0d", qk.f());
  end
endmodule
"#;

/// Rows of `SRC_BARE` and the class whose `n_t` each names: `C` for `M`,
/// `K` and `L`, `Z` where the name stands for class `Z`.
const BARE_ROWS: [(&str, &str); 11] = [
    ("bare_module", "C"),
    ("bare_package", "C"),
    ("bare_class", "C"),
    ("binding_module", "C"),
    ("binding_class", "C"),
    ("binding_class_scoped", "Z"),
    ("binding_package_scoped", "Z"),
    ("import_wildcard", "Z"),
    ("import_explicit", "Z"),
    ("import_class_module", "Z"),
    ("import_class_package", "Z"),
];

/// §3.13, §23.4: the bare names `n_t` and `T` in a class nested in a
/// module's class, in a class derived from it and in a module nested in
/// another name the module's declarations, which the tables do not tie to
/// the instance, so where the compilation unit declares the same name with
/// the other state the start value stays x, and only the rows of a 4-state
/// type are checked. Where every declaration has the same state the start
/// value is decided. `{U}` is the state of the compilation unit's `n_t` and
/// `T`, `{M}` that of the modules' `n_t` and of the type bound to `T`.
const SRC_NESTED: &str = r#"
typedef {U} [7:0] n_t;
typedef {U} [31:0] T;
module nm #(type T = int) ();
  typedef {M} [7:0] n_t;
  class K;
    class I;
      function n_t f(); if (f == 0) f = 9; else f = 10; endfunction
      function T g(); if (g == 0) g = 9; else g = 10; endfunction
    endclass
  endclass
  class F extends K::I;
    function n_t h(); if (h == 0) h = 9; else h = 10; endfunction
  endclass
  K::I ki = new;
  F fe = new;
endmodule
module nout ();
  typedef {M} [7:0] n_t;
  module nin ();
    function automatic n_t f(); if (f == 0) f = 9; else f = 10; endfunction
  endmodule
  nin ni ();
endmodule
module top;
  function automatic n_t f(); if (f == 0) f = 9; else f = 10; endfunction
  function automatic T g(); if (g == 0) g = 9; else g = 10; endfunction
  nm #({M} [7:0]) u ();
  nout no ();
  initial begin
    $display("R|nested_class %0d", u.ki.f());
    $display("R|nested_class_param %0d", u.ki.g());
    $display("R|derived_inherited %0d", u.fe.f());
    $display("R|derived_inherited_param %0d", u.fe.g());
    $display("R|derived_own %0d", u.fe.h());
    $display("R|nested_module %0d", no.ni.f());
    $display("R|unit %0d", f());
    $display("R|unit_param %0d", g());
  end
endmodule
"#;

/// Rows of `SRC_NESTED`, each with whether it names the modules'
/// declaration rather than the compilation unit's.
const NESTED_ROWS: [(&str, bool); 8] = [
    ("nested_class", true),
    ("nested_class_param", true),
    ("derived_inherited", true),
    ("derived_inherited_param", true),
    ("derived_own", true),
    ("nested_module", true),
    ("unit", false),
    ("unit_param", false),
];

/// The `R|` lines of `src` run with `args`, in a directory of its own named
/// by `tag` and `env`, with `env` set.
fn run(tag: &str, src: &str, env: Option<(&str, &str)>, args: &[&str]) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!(
        "xezim_return_variable_scope_{}_{tag}_{}",
        std::process::id(),
        env.map_or("default", |(k, _)| k)
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("design.sv"), src).expect("write source");
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.arg("--no-cache")
        .args(args)
        .arg("design.sv")
        .current_dir(&dir);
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
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("R|"))
        .map(str::to_string)
        .collect()
}

/// Every design; `four_state` also checks the rows of 4-state types.
fn check(env: Option<(&str, &str)>, four_state: bool) {
    for (unit, other, rows) in [("logic", "bit", &ROWS_A[..]), ("bit", "logic", &ROWS_B[..])] {
        let src = SRC.replace("{U}", unit).replace("{O}", other);
        let got = run(unit, &src, env, &[]);
        for (w, _) in rows.iter().filter(|(_, x)| four_state || !x) {
            assert!(
                got.iter().any(|g| g == w),
                "{env:?}, $unit {unit}: no {w:?} in {got:?}"
            );
        }
    }
    for (t, a, b) in TPARAM_DESIGNS {
        let src = SRC_TPARAM
            .replace("{T}", t)
            .replace("{A}", a)
            .replace("{B}", b);
        let got = run(&format!("tparam_{t}_{a}_{b}"), &src, env, &[]);
        let state = |c: &str| match c {
            "A" => a,
            "B" => b,
            _ => t,
        };
        for (row, c, resolved) in TPARAM_ROWS {
            let x = state(c) == "logic";
            if !(x || resolved) || (x && !four_state) {
                continue;
            }
            for order in ["1", "2"] {
                let w = format!("R|{order}.{row} {}", if x { 10 } else { 9 });
                assert!(
                    got.contains(&w),
                    "{env:?}, T {t}, A {a}, B {b}: no {w:?} in {got:?}"
                );
            }
        }
    }
    // Also with `bp` imported into the compilation unit, which makes `K` in
    // the top module `bp::K`, so class `Z`.
    for (c, z) in [("bit", "logic"), ("logic", "bit")] {
        let plain = SRC_BARE.replace("{C}", c).replace("{Z}", z);
        let unit = plain.replace("module top;", "import bp::*;\nmodule top;");
        for (tag, src, in_unit) in [("bare", plain, false), ("bare_unit", unit, true)] {
            let got = run(&format!("{tag}_{c}"), &src, env, &[]);
            for (row, class) in BARE_ROWS {
                let class = if in_unit && row == "bare_package" {
                    "Z"
                } else {
                    class
                };
                if !four_state || (if class == "Z" { z } else { c }) == "bit" {
                    continue;
                }
                let w = format!("R|{row} 10");
                assert!(got.contains(&w), "{env:?}, {tag}, {c}: no {w:?} in {got:?}");
            }
        }
    }
    // The two states each way round, and the same state everywhere.
    for (u, m) in [("bit", "logic"), ("logic", "bit"), ("bit", "bit")] {
        let src = SRC_NESTED.replace("{U}", u).replace("{M}", m);
        let got = run(&format!("nested_{u}_{m}"), &src, env, &[]);
        for (row, in_module) in NESTED_ROWS {
            let x = (if in_module { m } else { u }) == "logic";
            if (x && !four_state) || (!x && u != m) {
                continue;
            }
            let w = format!("R|{row} {}", if x { 10 } else { 9 });
            assert!(
                got.contains(&w),
                "{env:?}, $unit {u}, modules {m}: no {w:?} in {got:?}"
            );
        }
    }
    // Both orders, each also first in a run of its own.
    let (head, rest) = SRC_SIBLINGS.split_at(SRC_SIBLINGS.find("    // order 1").unwrap());
    let (one, rest) = rest.split_at(rest.find("    // order 2").unwrap());
    let (two, tail) = rest.split_at(rest.find("  end").unwrap());
    for (tag, src) in [
        ("siblings", SRC_SIBLINGS.to_string()),
        ("siblings_swapped", format!("{head}{two}{one}{tail}")),
    ] {
        let got = run(tag, &src, env, &[]);
        for (n, x) in ROWS_SIBLINGS.iter().filter(|(_, x)| four_state || !x) {
            for order in ["1", "2"] {
                let w = format!("R|{order}.{n} {}", if *x { 10 } else { 9 });
                assert!(got.contains(&w), "{env:?}, {tag}: no {w:?} in {got:?}");
            }
        }
    }
}

/// Default tiers: these bodies run interpreted for their first calls.
#[test]
fn clashing_type_names_resolve_in_their_scope() {
    check(None, true);
}

/// Everything interpreted.
#[test]
fn clashing_type_names_resolve_in_their_scope_interpreted() {
    check(Some(("XEZIM_COMPILE_METHODS", "0")), true);
}

/// Methods compiled on their first call; compiled code starts a 4-state
/// return at 0, a separate fault, so the 4-state rows are not checked here.
#[test]
fn clashing_type_names_resolve_in_their_scope_first_call_tier() {
    check(Some(("XEZIM_METHOD_TIER", "0")), false);
}

/// Annex D.9: a run restored from a checkpoint starts these return
/// variables as the uninterrupted run does. Each row is shown at 0 or 5 and
/// again at 10; the checkpoint is taken at 7, so the restored run shows the
/// later ones only.
#[test]
fn clashing_type_names_resolve_in_their_scope_after_restore() {
    for (unit, other, rows) in [("logic", "bit", &ROWS_A[..]), ("bit", "logic", &ROWS_B[..])] {
        let src = SRC
            .replace("{U}", unit)
            .replace("{O}", other)
            .replace("initial #1 $display", "initial repeat (2) #5 $display")
            .replace("u = new;\n", "u = new;\n    repeat (2) begin\n")
            .replace(
                "f_unit_enum());\n  end\n",
                "f_unit_enum());\n      #10;\n    end\n  end\n",
            );
        let ck = std::env::temp_dir().join(format!(
            "xezim_return_variable_scope_{}_{unit}.ckpt",
            std::process::id()
        ));
        let ck = ck.to_str().unwrap();
        let shown = src.matches("$display(\"R|").count();
        // A directory of its own: the default-mode test uses `unit`'s.
        let tag = format!("restore_{unit}");
        let saved = run(&tag, &src, None, &["--save-at", &format!("7ns,{ck}")]);
        assert_eq!(saved.len(), 2 * shown, "$unit {unit}: {saved:?}");
        let restored = run(&tag, &src, None, &["--restore", ck]);
        let _ = std::fs::remove_file(ck);
        assert_eq!(restored.len(), shown, "$unit {unit}: {restored:?}");
        for (w, _) in rows {
            assert!(
                restored.iter().any(|g| g == w),
                "$unit {unit}: no {w:?} after restore in {restored:?}"
            );
        }
    }
}
