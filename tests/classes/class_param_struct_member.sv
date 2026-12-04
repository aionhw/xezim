// ============================================================================
// g1704 — Member select on a struct-typed class value parameter read via
// class scope resolution (C#()::Cfg.Member) returns 0 — or an unrelated
// object's property
//
// A packed-struct-typed class value parameter read through class scope
// resolution and then projected to one member is legal per IEEE 1800-2023
// §8.25.1 (a parameterized class specialization is a class scope; its
// value parameters are visible behind ::) and §10.9 (member select on a
// struct value). The reference simulator prints 12 for the primary shape;
// xezim 0.11.7 (git 20ca82ab) prints 0.
//
// Root cause (confirmed by the heap-probe in G): the whole-value read
// C#()::Cfg is CORRECT — bit-exact — but the member projection off it has
// no arm in the AST interpreter's eval_expr_member_access
// (src/compiler/simulator/expressions/member_access.rs, terminal fallback
// ~line 1371): chain_base_packed_struct cannot resolve a class-name root,
// struct_base_name returns None for a MemberAccess base, and
// typedef_layout_member only indexes UNPACKED struct layouts. The terminal
// fallback then evaluates the base (the whole packed-struct value) and
// treats its BITS as a heap handle; no object at that handle yields
// Value::zero(32) — the observed 0. When an object DOES live at the
// colliding handle, the read silently returns THAT object's property
// (G): wrong data, not just 0.
//
// The bare spelling inside a static method (Cfg.A, no qualifier) hits the
// same terminal fallback for PACKED structs (E); for UNPACKED structs the
// bare spelling works (control M) because typedef_layout_member indexes
// unpacked layouts — the asymmetry pins the gap. An explicit
// specialization override (C#('{Member:55})) fails one step earlier:
// even the whole-value read comes back x (B, F).
//
// Staged exactly as the issue files it — one PRIMARY pair per shape, each
// with its control, so a fix that only patches the default specialization
// (breaking B/F), only the qualified spelling (breaking E), or that
// answers member selects from static storage instead of the parameter
// (breaking the H/I/J/K/L/M/N controls) is caught:
//   A (PRIMARY) qualified default member select — the exact g1704 shape
//   B (PRIMARY) qualified member select, explicit override specialization
//   C (PRIMARY) qualified multi-member selects (.A/.B/.C)
//   D (PRIMARY) qualified member select, unpacked struct parameter
//   E (PRIMARY) bare member select inside a static method (packed)
//   F (PRIMARY) default and override specializations of one class
//   G (PRIMARY, hazard) the misread returns an UNRELATED object's property
//   H (control) whole-struct value read via ===
//   I (control) copy the parameter to a local, then member-select
//   J (control) static struct PROPERTY member select via class scope
//   K (control) scalar int class parameter via ::
//   L (control) module localparam struct member select
//   M (control) unpacked struct, bare member select in a static method
//   N (control) non-parameterized class static struct property
//   O (PRIMARY) parameterized class declared inside a package
//   O (control) non-parameterized class static struct property in a package
//   P (PRIMARY) typedef alias standing in for the parameterized class
//   Q (PRIMARY) class nested inside a class
//   R (PRIMARY) value parameter inherited from a base class
//   S (PRIMARY) class carrying a type parameter alongside the value one
//   T (PRIMARY) two value parameters on one class, projected separately
//   U (PRIMARY) class-scope localparam struct, same :: spelling
//   V (PRIMARY) instance (non-static) method, default + override spec
//   W (PRIMARY) projection in other expression positions: new() argument,
//               loop accumulator, array element, queue, assert condition,
//               int'() cast — a fix that only patches the display path
//               still fails these
//   X (PRIMARY, hazard) an enclosing-scope variable named EXACTLY like the
//               parameter: the projection silently returns THAT variable's
//               field (1234) instead of the parameter's (11), in the
//               static, instance and override spellings alike — wrong data,
//               not 0, so nothing looks broken
//   X (control) the outer variable itself, and the same shadowing over
//               scalar and string parameters (which do resolve correctly)
//   Y (PRIMARY, hazard) member names that double as method-style member
//               names (.size / .len / .name) — the projection returns 0
//   Y (control) .len() / .name() on a NON-struct class parameter
//   Z (PRIMARY, adjacent) a based-literal DEFAULT on a class value parameter
//               is read as the DECIMAL value of the literal's digit text:
//               4'b1011 -> 1011 (not 11), 4'hA -> x (not 10). Different
//               root cause from A..Y — the parameter-default evaluator, not
//               the member-access path — but found in the same sweep and
//               equally silent. Parenthesising the literal, overriding it
//               explicitly, and module scope all take the normal expression
//               path and are correct (Z controls).
//   AA (PRIMARY) nested packed struct — recurse into the inner struct
//   AB (PRIMARY) packed union — every member aliases the same bits
//   AC (PRIMARY) unpacked struct carrying a real member
//   AD (PRIMARY) array of packed structs as a value parameter (Cfg[i].Member)
//   AE (PRIMARY) member declared-type variations: signed, unsigned, 2-state,
//                wide (longint), byte, shortint, time, enum
//   AF (PRIMARY) class-scope static function returning a struct (call base)
//   AG (PRIMARY) package-scoped class localparam struct (pkg::Cls::LP base)
//   AH (PRIMARY) nested class localparam struct (Outer::Inner::LP base)
//   AI (PRIMARY) this.Cfg / super.Cfg base expressions inside methods
//   AJ (PRIMARY) the projection inside a constraint block
//   AK (PRIMARY) the projection feeding $sformatf / $cast / case / foreach
// ============================================================================

`ifndef SVTEST_DEFS_SVH
`define SVTEST_DEFS_SVH
`define SVTEST_INIT \
int failures = 0;
`define SVTEST_CHECK(expr, msg) \
if (!(expr)) begin \
  failures++; \
  $display("FAIL @%0t : %s", $time, msg); \
end
`define SVTEST_PASSFAIL \
if (failures == 0) begin \
  $display("TEST_PASS"); \
end else begin \
  $display("TEST_FAIL count=%0d", failures); \
  $fatal(1); \
end
`endif

// g1704 primary shape: one-member packed struct (as filed).
typedef struct packed { int Member; } cfg_t;
// Multi-member packed struct: each projection must pick its own field.
typedef struct packed { int A; int B; bit [7:0] C; } cfgm_t;
// Unpacked struct: the qualified spelling fails for it too (D).
typedef struct { int A; int B; } ucfg_t;
// Hazard shape: Member is the LSB field, so the whole packed value is
// small enough to collide with a live heap handle (G).
typedef struct packed { int hi; int Member; } cfgh_t;

class parameterized_class #(parameter cfg_t Cfg = '{Member: 12});
endclass

class multi_class #(parameter cfgm_t Cfg = '{A: 11, B: 22, C: 8'hAB});
  static function int getA(); return Cfg.A; endfunction
  static cfgm_t sp = '{A: 33, B: 44, C: 8'hCD};
endclass

class unpacked_class #(parameter ucfg_t Cfg = '{A: 31, B: 32});
  static function int getA(); return Cfg.A; endfunction
endclass

class hazard_class #(parameter cfgh_t Cfg = '{hi: 0, Member: 2});
endclass

class scalar_class #(parameter int W = 7);
endclass

// N control: same member-select shape, no parameters.
class plain_class;
  static cfgm_t ssp = '{A: 55, B: 66, C: 8'hEF};
endclass

// G: objects whose property name collides with the struct member name.
class dummy_class;
  int Member;
  function new(); Member = 99; endfunction
endclass

// ---------------------------------------------------------------------------
// Cousin shapes (checks O..Z). Each is the same projection — member select on
// a struct-typed class value parameter read through class scope resolution —
// reached by a different spelling or context, plus two hazard families.
// ---------------------------------------------------------------------------

// O: parameterized class declared inside a package.
package pkgC;
  typedef struct packed { int Member; } pcfg_t;
  typedef struct packed { int A; int B; bit [7:0] C; } pmcfg_t;
  class PP #(parameter pcfg_t Cfg = '{Member: 77});
    static function int getMember(); return Cfg.Member; endfunction
  endclass
  class Plain;                                    // O control: no parameters
    static pmcfg_t ssp = '{A: 55, B: 66, C: 8'hEF};
  endclass
endpackage

// P: typedef alias for a parameterized class.
typedef parameterized_class alias1_t;
typedef multi_class         alias2_t;

// Q: class nested inside a class.
class Outer;
  class Inner #(parameter cfg_t Cfg = '{Member: 88}); endclass
endclass

// R: value parameter inherited from a base class.
class Base #(parameter cfg_t Cfg = '{Member: 66}); endclass
class Derived extends Base#(); endclass

// S: class carrying a type parameter AND a value parameter.
class TP #(type T = int, parameter cfg_t Cfg = '{Member: 21}); endclass

// T: two value parameters on one class.
class Multi #(parameter cfg_t C1 = '{Member: 13}, parameter cfg_t C2 = '{Member: 24});
  static function int getBoth(); return C1.Member + C2.Member; endfunction
endclass

// U: class-scope localparam struct (not a parameter port).
class LpClass;
  localparam cfg_t LP = '{Member: 45};
endclass

// V: instance (non-static) method, bare spelling.
class inst_class #(parameter cfgm_t Cfg = '{A: 11, B: 22, C: 8'hAB});
  function int getA(); return Cfg.A; endfunction
endclass

// W: the projection feeding other expression positions.
class Consumer;
  int v;
  function new(int x); v = x; endfunction
endclass

// X (hazard): an enclosing-scope variable that shares its NAME with the class
// value parameter. The bare spelling inside the method must still read the
// parameter. The spelling (ShCfg) is unique to this family so the classes
// above keep resolving exactly as they did.
cfgm_t ShCfg = '{A: 1234, B: 5678, C: 8'h77};
class shadow_class #(parameter cfgm_t ShCfg = '{A: 11, B: 22, C: 8'hAB});
  static function int getA(); return ShCfg.A; endfunction
  function int getAInst(); return ShCfg.A; endfunction
endclass
// X controls: identical shadowing over NON-struct parameter types.
int    ShW = 99;
class shadow_int #(parameter int ShW = 7);
  static function int getW(); return ShW; endfunction
endclass
string ShS = "zzz";
class shadow_str #(parameter string ShS = "abcd");
  static function int getLen(); return ShS.len(); endfunction
endclass

// Y (hazard): member names that double as built-in method-style member names
// (.size / .len / .name), which the projection can mistake for a method call.
typedef struct packed { int hi; int size; } cfgsz_t;
typedef struct packed { int hi; int len;  } cfgln_t;
typedef struct packed { int hi; int name; } cfgnm_t;
class size_class #(parameter cfgsz_t Cfg = '{hi: 0, size: 3}); endclass
class len_class  #(parameter cfgln_t Cfg = '{hi: 0, len:  4}); endclass
class name_class #(parameter cfgnm_t Cfg = '{hi: 0, name: 5}); endclass
// Y controls: method-style select off a NON-struct class parameter works.
class str_param_cls #(parameter string Str = "abcd"); endclass
typedef enum bit [1:0] { RED = 1, GREEN = 2 } color_e;
class enum_param_cls #(parameter color_e E = GREEN); endclass

// Z (adjacent defect, same sweep): a based-literal DEFAULT on a class value
// parameter is read as the DECIMAL value of the literal's digit text
// (4'b1011 -> 1011, 4'hA -> x). Parenthesising the literal, or supplying an
// explicit override, takes the normal expression path and is correct; module
// scope is correct.
class bin_param  #(parameter bit [3:0] M = 4'b1011);    endclass
class hex_param  #(parameter bit [3:0] M = 4'hA);       endclass
class paren_param #(parameter bit [3:0] M = (4'b1011)); endclass

// ---------------------------------------------------------------------------
// Cousin shapes (checks AA..AK), added by sweeping the same projection defect
// through different struct LAYOUTS, different BASE expressions, and different
// EVALUATION CONTEXTS. Each is legal per IEEE 1800-2023 and passes on the
// reference simulator; each fails on xezim 0.11.7 (git 20ca82ab) for the same reason as
// A..Y — the projection off a struct-typed class value has no arm in
// eval_expr_member_access, so the terminal fallback treats the whole packed
// value's bits as a heap handle.
// ---------------------------------------------------------------------------

// AA: nested packed struct — the projection must recurse into the inner struct.
typedef struct packed { int hi; } inner_t;
typedef struct packed { inner_t inner; int lo; } nest_t;
class nest_class #(parameter nest_t Cfg = '{inner: '{hi: 7}, lo: 9});
endclass

// AB: packed union — every member aliases the same bits.
typedef union packed { int Member; bit [31:0] raw; } uni_t;
class union_class #(parameter uni_t Cfg = 32'd21);
endclass

// AC: unpacked struct carrying a real member.
typedef struct { real r; int i; } realcfg_t;
class real_class #(parameter realcfg_t Cfg = '{r: 1.5, i: 3});
endclass

// AD: array of packed structs as a value parameter.
typedef struct packed { int Member; } arrcfg_t;
class arr_class #(parameter arrcfg_t Cfg [2] = '{'{Member: 31}, '{Member: 32}});
endclass

// AE: member declared-type variations (signed, 2-state, wide, small, time, enum).
typedef struct packed { int signed s; int unsigned u; } sgn_t;
typedef struct packed { bit [7:0] b; int i; } twost_t;
typedef struct packed { longint l; int i; } wide_t;
typedef struct packed { byte b; shortint s; int i; } small_t;
typedef struct packed { time t; int i; } tmcfg_t;
typedef struct packed { color_e e; int i; } enumcfg_t;
class sgn_class   #(parameter sgn_t    Cfg = '{s: -5, u: 6}); endclass
class two_class   #(parameter twost_t  Cfg = '{b: 8'hA5, i: 7}); endclass
class wide_class  #(parameter wide_t   Cfg = '{l: 64'h123456789ABCDEF0, i: 7}); endclass
class small_class #(parameter small_t  Cfg = '{b: 8'hA5, s: 16'h1234, i: 7}); endclass
class time_class  #(parameter tmcfg_t  Cfg = '{t: 100, i: 7}); endclass
class enum_class  #(parameter enumcfg_t Cfg = '{e: GREEN, i: 7}); endclass

// AF: class-scope static function returning a struct (call-result base).
class fn_class;
  static function cfg_t get_cfg();
    cfg_t c = '{Member: 41};
    return c;
  endfunction
endclass

// AG: package-scoped class localparam struct (pkg::Cls::LP base).
package pkgF;
  typedef struct packed { int Member; } pcfgF_t;
  class LpCls;
    localparam pcfgF_t LP = '{Member: 43};
  endclass
endpackage

// AH: nested class localparam struct (Outer::Inner::LP base).
class OuterLp;
  class InnerLp;
    localparam cfg_t LP = '{Member: 44};
  endclass
endclass

// AI: this.Cfg / super.Cfg base expressions inside methods.
class ThisCls #(parameter cfg_t Cfg = '{Member: 51});
  function int getA(); return this.Cfg.Member; endfunction
endclass
class BaseCls #(parameter cfg_t Cfg = '{Member: 52});
endclass
class DerivedCls extends BaseCls#();
  function int getA(); return super.Cfg.Member; endfunction
endclass

// AJ: the projection inside a constraint block.
class cons_class #(parameter cfg_t Cfg = '{Member: 61});
  rand int x;
  constraint c { x == Cfg.Member; }
endclass

// AK: the projection feeding format / cast / case / foreach contexts.
class disp_class #(parameter cfg_t Cfg = '{Member: 71});
endclass

module top;
  localparam cfgm_t LP = '{A: 77, B: 88, C: 8'hEF};
  localparam bit [3:0] LP_BIN = 4'b1011;   // Z control: module scope is fine

  dummy_class d0; dummy_class d1; dummy_class d2; dummy_class d3;

  initial begin
    `SVTEST_INIT
    cfg_t l;

    // A (PRIMARY): the exact g1704 shape — qualified default member select.
    `SVTEST_CHECK(parameterized_class#()::Cfg.Member === 12, "A qualified default member select")

    // B (PRIMARY): explicit override specialization. Fails one step
    // earlier than A on xezim: even the whole-value read is x.
    `SVTEST_CHECK(parameterized_class#('{Member: 55})::Cfg === 55, "B override whole-value read")
    `SVTEST_CHECK(parameterized_class#('{Member: 55})::Cfg.Member === 55, "B override member select")

    // C (PRIMARY): multi-member struct — each projection picks its field.
    `SVTEST_CHECK(multi_class#()::Cfg.A === 11, "C qualified .A")
    `SVTEST_CHECK(multi_class#()::Cfg.B === 22, "C qualified .B")
    `SVTEST_CHECK(multi_class#()::Cfg.C === 8'hAB, "C qualified .C")

    // D (PRIMARY): unpacked struct parameter, qualified spelling.
    `SVTEST_CHECK(unpacked_class#()::Cfg.A === 31, "D unpacked qualified member select")

    // E (PRIMARY): bare member select inside a static method (packed).
    `SVTEST_CHECK(multi_class#()::getA() === 11, "E bare member select in static method")

    // F (PRIMARY): default and override specializations of one class
    // each own their parameter value.
    `SVTEST_CHECK(multi_class#()::Cfg.A === 11, "F default specialization member select")
    `SVTEST_CHECK(multi_class#('{A: 111, B: 222, C: 8'hCC})::Cfg.A === 111, "F override specialization member select")

    // H (control): the whole-value read is bit-exact — the parameter
    // itself is stored correctly; only the projection is broken.
    // 72'h0000000B00000016AB = {A:11, B:22, C:8'hAB} packed.
    `SVTEST_CHECK(parameterized_class#()::Cfg === 12, "H whole-value read")
    `SVTEST_CHECK(multi_class#()::Cfg === 72'h0000000B00000016AB, "H multi whole-value read")

    // I (control): copy the parameter to a local, then member-select.
    l = parameterized_class#()::Cfg;
    `SVTEST_CHECK(l.Member === 12, "I copy-to-local member select")

    // J (control): static struct PROPERTY member select via class scope —
    // the storage-backed spelling works; only the parameter spelling fails.
    `SVTEST_CHECK(multi_class#()::sp.A === 33, "J static property member select")

    // K (control): scalar class value parameter via ::.
    `SVTEST_CHECK(scalar_class#()::W === 7, "K scalar class parameter")

    // L (control): module localparam struct member select.
    `SVTEST_CHECK(LP.A === 77, "L localparam member select")

    // M (control): unpacked struct, bare spelling in a static method —
    // works while the qualified spelling (D) fails: the asymmetry that
    // pins the projection gap to the qualified path.
    `SVTEST_CHECK(unpacked_class#()::getA() === 31, "M unpacked bare member select")

    // N (control): non-parameterized class, static struct property.
    `SVTEST_CHECK(plain_class::ssp.A === 55, "N plain class static property")

    // G (PRIMARY, hazard): allocate objects so a live object sits at the
    // handle the whole-value bits collide with. The member select must
    // read the parameter (2), not the unrelated object's property (99).
    // The whole-value read on the line before is the proof the parameter
    // holds 2 while the projection returns the phantom's 99.
    d0 = new(); d1 = new(); d2 = new(); d3 = new();
    `SVTEST_CHECK(hazard_class#()::Cfg === 2, "G hazard whole-value read")
    `SVTEST_CHECK(hazard_class#()::Cfg.Member === 2, "G hazard: member select reads an unrelated object")

    // ---- cousin shapes ----------------------------------------------------

    // O (PRIMARY): parameterized class declared inside a package.
    `SVTEST_CHECK(pkgC::PP#()::Cfg.Member === 77, "O package-scoped class member select")
    `SVTEST_CHECK(pkgC::PP#()::getMember() === 77, "O package-scoped bare member select")
    `SVTEST_CHECK(pkgC::Plain::ssp.A === 55, "O control package class static property")

    // P (PRIMARY): typedef alias standing in for the parameterized class.
    `SVTEST_CHECK(alias1_t::Cfg.Member === 12, "P typedef alias member select")
    `SVTEST_CHECK(alias2_t::Cfg.A === 11, "P typedef alias multi-member select")
    `SVTEST_CHECK(alias2_t::getA() === 11, "P typedef alias static method")

    // Q (PRIMARY): class nested inside a class.
    `SVTEST_CHECK(Outer::Inner#()::Cfg.Member === 88, "Q nested class member select")

    // R (PRIMARY): value parameter inherited from the base class.
    `SVTEST_CHECK(Derived::Cfg.Member === 66, "R inherited parameter member select")

    // S (PRIMARY): class carrying a type parameter alongside the value one.
    `SVTEST_CHECK(TP#()::Cfg.Member === 21, "S type-parameter class member select")
    `SVTEST_CHECK(TP#(bit)::Cfg.Member === 21, "S type-parameter override member select")

    // T (PRIMARY): two value parameters on one class; project off each.
    `SVTEST_CHECK(Multi#()::C1.Member === 13, "T first parameter member select")
    `SVTEST_CHECK(Multi#()::C2.Member === 24, "T second parameter member select")
    `SVTEST_CHECK(Multi#()::getBoth() === 37, "T both parameters in a method")

    // U (PRIMARY): class-scope localparam struct, same :: spelling.
    `SVTEST_CHECK(LpClass::LP.Member === 45, "U class localparam member select")

    // V (PRIMARY): instance (non-static) method, bare spelling, default and
    // override specializations.
    `SVTEST_CHECK(f_inst_member() === 11, "V instance method member select")
    `SVTEST_CHECK(f_inst_member_ovr() === 111, "V instance method override member select")

    // W (PRIMARY): the projection feeding other expression positions — a fix
    // that only patches the $display path would still fail these.
    `SVTEST_CHECK(f_newarg() === 11, "W member select as constructor argument")
    `SVTEST_CHECK(f_for() === 22, "W member select in loop accumulator")
    `SVTEST_CHECK(f_arr() === 11, "W member select into array element")
    `SVTEST_CHECK(f_queue() === 11, "W member select through queue")
    `SVTEST_CHECK(f_assert() === 1, "W member select in assertion condition")
    `SVTEST_CHECK(int'(multi_class#()::Cfg.A) === 11, "W member select under int cast")

    // X (PRIMARY, hazard): an enclosing-scope variable named exactly like the
    // parameter. The method must read the parameter (11), not the variable
    // (1234) — silent wrong data, not a 0.
    `SVTEST_CHECK(shadow_class#()::getA() === 11, "X hazard: member select reads an outer same-named variable")
    `SVTEST_CHECK(f_shadow_inst() === 11, "X hazard: instance method reads outer variable")
    `SVTEST_CHECK(shadow_class#('{A: 111, B: 222, C: 8'hCC})::getA() === 111, "X hazard: override specialization reads outer variable")
    // X controls: the outer variable itself, and the same shadowing over
    // non-struct parameter types (these already resolve to the parameter).
    `SVTEST_CHECK(ShCfg.A === 1234, "X control outer variable member select")
    `SVTEST_CHECK(shadow_int#()::getW() === 7, "X control shadowed scalar parameter")
    `SVTEST_CHECK(shadow_str#()::getLen() === 4, "X control shadowed string parameter")

    // Y (PRIMARY, hazard): member names that double as method-style names.
    `SVTEST_CHECK(size_class#()::Cfg.size === 3, "Y member named size")
    `SVTEST_CHECK(len_class#()::Cfg.len === 4, "Y member named len")
    `SVTEST_CHECK(name_class#()::Cfg.name === 5, "Y member named name")
    // Y controls: method-style select off a non-struct class parameter works.
    `SVTEST_CHECK(str_param_cls#()::Str.len() === 4, "Y control string parameter .len()")
    `SVTEST_CHECK(enum_param_cls#()::E.name() == "GREEN", "Y control enum parameter .name()")

    // Z (PRIMARY, adjacent): based-literal default on a class value parameter.
    `SVTEST_CHECK(bin_param#()::M === 11, "Z binary-literal class parameter default")
    `SVTEST_CHECK(hex_param#()::M === 10, "Z hex-literal class parameter default")
    // Z controls: parenthesising the literal and an explicit override both
    // take the normal expression path; module scope is unaffected.
    `SVTEST_CHECK(paren_param#()::M === 11, "Z control parenthesised literal default")
    `SVTEST_CHECK(bin_param#(4'b0101)::M === 5, "Z control explicit override")
    `SVTEST_CHECK(LP_BIN === 11, "Z control module localparam literal")

    // ---- cousin shapes (AA..AK) -------------------------------------------

    // AA (PRIMARY): nested packed struct — recurse into the inner struct.
    `SVTEST_CHECK(nest_class#()::Cfg.inner.hi === 7, "AA nested struct projection")
    `SVTEST_CHECK(nest_class#()::Cfg.lo === 9, "AA nested struct sibling")

    // AB (PRIMARY): packed union — every member aliases the same bits.
    `SVTEST_CHECK(union_class#()::Cfg.Member === 21, "AB union projection")
    `SVTEST_CHECK(union_class#()::Cfg.raw === 21, "AB union raw projection")

    // AC (PRIMARY): unpacked struct carrying a real member.
    `SVTEST_CHECK(real_class#()::Cfg.r == 1.5, "AC real member")
    `SVTEST_CHECK(real_class#()::Cfg.i === 3, "AC real sibling")

    // AD (PRIMARY): array of packed structs as a value parameter.
    `SVTEST_CHECK(arr_class#()::Cfg[0].Member === 31, "AD array of structs [0]")
    `SVTEST_CHECK(arr_class#()::Cfg[1].Member === 32, "AD array of structs [1]")

    // AE (PRIMARY): member declared-type variations.
    `SVTEST_CHECK(sgn_class#()::Cfg.s === -5, "AE signed member")
    `SVTEST_CHECK(sgn_class#()::Cfg.u === 6, "AE unsigned member")
    `SVTEST_CHECK(two_class#()::Cfg.b === 8'hA5, "AE two-state member")
    `SVTEST_CHECK(wide_class#()::Cfg.l === 64'h123456789ABCDEF0, "AE wide member")
    `SVTEST_CHECK(small_class#()::Cfg.b === 8'hA5, "AE byte member")
    `SVTEST_CHECK(small_class#()::Cfg.s === 16'h1234, "AE shortint member")
    `SVTEST_CHECK(time_class#()::Cfg.t === 100, "AE time member")
    `SVTEST_CHECK(enum_class#()::Cfg.e === GREEN, "AE enum member")

    // AF (PRIMARY): class-scope static function returning a struct.
    `SVTEST_CHECK(fn_class::get_cfg().Member === 41, "AF class static fn struct")

    // AG (PRIMARY): package-scoped class localparam struct.
    `SVTEST_CHECK(pkgF::LpCls::LP.Member === 43, "AG package class localparam")

    // AH (PRIMARY): nested class localparam struct.
    `SVTEST_CHECK(OuterLp::InnerLp::LP.Member === 44, "AH nested class localparam")

    // AI (PRIMARY): this.Cfg / super.Cfg base expressions.
    `SVTEST_CHECK(f_this() === 51, "AI this.Cfg.Member")
    `SVTEST_CHECK(f_super() === 52, "AI super.Cfg.Member")

    // AJ (PRIMARY): the projection inside a constraint block.
    `SVTEST_CHECK(f_cons() === 61, "AJ constraint projection")

    // AK (PRIMARY): the projection feeding format / cast / case / foreach.
    `SVTEST_CHECK(f_sformat() === 71, "AK sformatf %0d")
    `SVTEST_CHECK(f_cast() === 71, "AK $cast")
    `SVTEST_CHECK(f_case() === 71, "AK case")
    `SVTEST_CHECK(f_foreach() === 71, "AK foreach")

    `SVTEST_PASSFAIL
    $finish;
  end

  // Helpers for the cousin checks: each isolates one context for the
  // projection so a failure names the context, not just the expression.
  function automatic int f_inst_member();
    inst_class o = new;
    return o.getA();
  endfunction
  function automatic int f_inst_member_ovr();
    inst_class#('{A: 111, B: 222, C: 8'hCC}) o = new;
    return o.getA();
  endfunction
  function automatic int f_shadow_inst();
    shadow_class o = new;
    return o.getAInst();
  endfunction
  function automatic int f_newarg();
    Consumer c = new(multi_class#()::Cfg.A);
    return c.v;
  endfunction
  function automatic int f_for();
    int t = 0;
    for (int i = 0; i < 2; i++) t += multi_class#()::Cfg.A;
    return t;
  endfunction
  function automatic int f_arr();
    bit [31:0] v [0:3];
    v[0] = multi_class#()::Cfg.A;
    return v[0];
  endfunction
  function automatic int f_queue();
    int q[$];
    q.push_back(multi_class#()::Cfg.A);
    return q.pop_front();
  endfunction
  function automatic int f_assert();
    return (multi_class#()::Cfg.A == 11) ? 1 : 0;
  endfunction

  // Helpers for the AA..AK cousin checks: each isolates one base expression or
  // evaluation context so a failure names the context, not just the expression.
  function automatic int f_this();
    ThisCls o = new;
    return o.getA();
  endfunction
  function automatic int f_super();
    DerivedCls o = new;
    return o.getA();
  endfunction
  function automatic int f_cons();
    cons_class o = new;
    void'(o.randomize());
    return o.x;
  endfunction
  function automatic int f_sformat();
    string s = $sformatf("%0d", disp_class#()::Cfg.Member);
    return s.atoi();
  endfunction
  function automatic int f_cast();
    int v;
    void'($cast(v, disp_class#()::Cfg.Member));
    return v;
  endfunction
  function automatic int f_case();
    int v;
    case (disp_class#()::Cfg.Member)
      71: v = 71;
      default: v = 0;
    endcase
    return v;
  endfunction
  function automatic int f_foreach();
    int a[2];
    int v;
    foreach (a[i]) a[i] = disp_class#()::Cfg.Member;
    v = a[0];
    return v;
  endfunction
endmodule
