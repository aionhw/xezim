//! IEEE 1800-2023 §6.19 / §8.13 / §8.23 / §18.3 — the members of an
//! anonymous enum declared as a class property's type
//! (`rand enum {LOW, HIGH} scale;`) are constants of the class scope,
//! exactly like a class-local `typedef enum`'s members: visible bare in
//! constraints, methods and initializers, inherited by subclasses, and
//! reachable as `ClassName::LOW`.
//!
//! Only the typedef form was registered, so the property form was
//! rejected as an undeclared identifier in a constraint and read as
//! 0/x in methods, initializers, `localparam`s and scoped references.

use xezim::simulate;

fn run(src: &str) -> Vec<String> {
    let sim = simulate(src, 10_000).expect("must elaborate and run");
    sim.output
        .iter()
        .filter_map(|o| {
            let m = o.message.trim();
            m.starts_with("T|").then(|| m.to_string())
        })
        .collect()
}

/// §18.3: a constraint may name the members of the anonymous enum
/// declared on the randomized property itself.
#[test]
fn anon_enum_members_in_constraint() {
    let lines = run(
        "class seq_item;\n\
           rand bit [7:0] value;\n\
           rand enum {LOW, HIGH} scale;\n\
           constraint scale_c { if (scale == LOW) value < 50; else value >= 50; }\n\
         endclass\n\
         module top;\n\
           initial begin\n\
             seq_item item = new();\n\
             int bad = 0;\n\
             repeat (20) begin\n\
               void'(item.randomize());\n\
               if (item.scale == seq_item::LOW && item.value >= 50) bad++;\n\
               if (item.scale == seq_item::HIGH && item.value < 50) bad++;\n\
               if (item.scale != seq_item::LOW && item.scale != seq_item::HIGH) bad++;\n\
             end\n\
             $display(\"T|bad=%0d\", bad);\n\
           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|bad=0"]);
}

/// §6.19/§8.23: bare use in methods and initializers, a `localparam`
/// defined from a member, the scoped `ClassName::MEMBER` form, and
/// inheritance of the members by a subclass (§8.13).
#[test]
fn anon_enum_members_in_methods_initializers_and_scope() {
    let lines = run(
        "class base;\n\
           enum {LOW = 3, HIGH = 7} scale = HIGH;\n\
           int x = LOW;\n\
           localparam int P = HIGH;\n\
           function int f(); return HIGH; endfunction\n\
           function void g(); scale = LOW; endfunction\n\
         endclass\n\
         class derived extends base;\n\
           function int h(); return HIGH; endfunction\n\
           rand enum {OFF, ON} mode;\n\
           constraint mode_c { mode == ON; }\n\
         endclass\n\
         module top;\n\
           initial begin\n\
             derived o = new();\n\
             void'(o.randomize());\n\
             $display(\"T|%s %0d %0d %0d %0d %0d %0d\", o.scale.name(), o.x,\n\
                      base::P, o.f(), o.h(), base::LOW, derived::HIGH);\n\
             o.g();\n\
             $display(\"T|%s %s\", o.scale.name(), o.mode.name());\n           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|HIGH 3 7 7 7 3 7", "T|LOW ON"]);
}

/// §6.19: two classes may declare the same member names with different
/// values; each class scope resolves its own.
#[test]
fn anon_enum_same_names_in_two_classes() {
    let lines = run(
        "class a; enum {X = 1, Y = 2} s; function int f(); return Y; endfunction endclass\n\
         class b; enum {X = 10, Y = 20} s; function int f(); return Y; endfunction endclass\n\
         module top;\n\
           initial begin\n\
             a o1 = new(); b o2 = new();\n\
             $display(\"T|%0d %0d %0d %0d\", o1.f(), o2.f(), a::Y, b::Y);\n\
           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|2 20 2 20"]);
}

/// §6.19: an enum inside a struct property's type, a nested class's
/// property enum, and a package class's property enum (§26.3) install
/// their members in the enclosing class scope the same way.
#[test]
fn anon_enum_in_struct_nested_and_package_classes() {
    let lines = run(
        "package p;\n\
           class c;\n\
             rand enum {LOW, HIGH} scale;\n\
             constraint cc { scale == HIGH; }\n\
           endclass\n\
         endpackage\n\
         class outer;\n\
           struct packed { enum logic [1:0] {A = 1, B = 2} e; } s;\n\
           function int f(); return B; endfunction\n\
           class inner;\n\
             enum {LOW = 3, HIGH = 7} scale;\n\
             function int g(); return HIGH; endfunction\n\
           endclass\n\
         endclass\n\
         module top;\n\
           initial begin\n\
             outer o = new();\n\
             outer::inner i = new();\n\
             p::c pc = new();\n\
             void'(pc.randomize());\n\
             $display(\"T|%0d %0d %0d %s\", o.f(), i.g(),\n\
                      outer::inner::HIGH, pc.scale.name());\n           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|2 7 7 HIGH"]);
}

/// §6.19/§8.25: the enum's base width and member seeds are evaluated in
/// the declaring class's constant scope — a `#(...)` parameter sizing
/// the base and a body `localparam` seeding a member. Evaluating
/// against only the design-wide table collapsed `W` to 1 bit and `K`
/// to 0, so bare `HIGH`, `cfg#()::HIGH`, and the `randomize()` domain
/// all silently read `{0, 1}` instead of `{5, 6}` at 8 bits.
#[test]
fn anon_enum_members_use_class_parameter_scope() {
    let lines = run(
        "class cfg #(int W = 8);\n\
           localparam int K = 5;\n\
           rand enum logic [W-1:0] { LOW = K, HIGH } scale;\n\
           function int f(); return HIGH; endfunction\n\
           function int fw(); return $bits(HIGH); endfunction\n\
         endclass\n\
         module top;\n\
           initial begin\n\
             cfg c = new();\n\
             int bad = 0;\n\
             repeat (20) begin\n\
               void'(c.randomize());\n\
               if (!(c.scale == 5 || c.scale == 6)) bad++;\n\
             end\n\
             $display(\"T|%0d %0d %0d %0d\", c.f(), c.fw(), cfg#()::HIGH, bad);\n\
           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|6 8 6 0"]);
}

/// §18.3/§18.4: anonymous-enum COLLECTIONS draw each element from the
/// member domain. Only the fixed 1-D array form did; queue, dynamic,
/// associative, and N-D elements drew unconstrained 32-bit integers.
#[test]
fn anon_enum_collections_randomize_over_members() {
    let lines = run(
        "class cq_; rand enum {LOW=3, HIGH=7} q[$]; constraint c { q.size() == 4; } endclass\n\
         class cd_; rand enum {A=2, B=9} da[]; constraint c { da.size() == 4; } endclass\n\
         class ca_; rand enum {P=4, Q=11} aa[int]; endclass\n\
         class cn_; rand enum {M=5, N=13} nd[2][2]; endclass\n\
         class cf_; rand enum {F=6, G=14} fx[3]; endclass\n\
         module top;\n\
           initial begin\n\
             cq_ a = new(); cd_ b = new(); ca_ d = new(); cn_ e = new(); cf_ f = new();\n\
             int bad = 0;\n\
             d.aa[1] = ca_::P; d.aa[2] = ca_::P; d.aa[3] = ca_::P;\n\
             repeat (20) begin\n\
               if (!a.randomize() || !b.randomize() || !d.randomize()\n\
                   || !e.randomize() || !f.randomize()) bad++;\n\
               foreach (a.q[i]) if (!(a.q[i] == 3 || a.q[i] == 7)) bad++;\n\
               foreach (b.da[i]) if (!(b.da[i] == 2 || b.da[i] == 9)) bad++;\n\
               foreach (d.aa[k]) if (!(d.aa[k] == 4 || d.aa[k] == 11)) bad++;\n\
               foreach (e.nd[i,j]) if (!(e.nd[i][j] == 5 || e.nd[i][j] == 13)) bad++;\n\
               foreach (f.fx[i]) if (!(f.fx[i] == 6 || f.fx[i] == 14)) bad++;\n\
             end\n\
             $display(\"T|bad=%0d\", bad);\n\
           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|bad=0"]);
}

/// §18.4: a nested `rand` sub-object's anonymous-enum members (scalar
/// and collection) and an anonymous-enum member of a `rand` struct
/// (written inline or through a typedef) draw from their domains. The
/// inline struct's members were not drawn at all.
#[test]
fn anon_enum_in_sub_object_and_rand_struct() {
    let lines = run(
        "class Inner;\n\
           rand enum {LOW=3, HIGH=7} scale;\n\
           rand enum {P=4, Q=11} q[$];\n\
           constraint cq { q.size() == 3; }\n\
         endclass\n\
         class Outer;\n\
           rand Inner sub;\n\
           rand struct { rand enum {S0=2, S1=9} mode; rand bit [3:0] v; } s;\n\
           typedef struct { rand enum {T0=5, T1=13} mode; rand bit [3:0] v; } t_t;\n\
           rand t_t t;\n\
           constraint csub { sub.scale inside {3, 7}; }\n\
           function new(); sub = new(); endfunction\n\
         endclass\n\
         module top;\n\
           initial begin\n\
             Outer o = new();\n\
             int bad = 0;\n\
             repeat (30) begin\n\
               if (!o.randomize()) bad++;\n\
               if (!(o.sub.scale == 3 || o.sub.scale == 7)) bad++;\n\
               foreach (o.sub.q[i]) if (!(o.sub.q[i] == 4 || o.sub.q[i] == 11)) bad++;\n\
               if (!(o.s.mode == 2 || o.s.mode == 9)) bad++;\n\
               if (!(o.t.mode == 5 || o.t.mode == 13)) bad++;\n\
             end\n\
             $display(\"T|bad=%0d\", bad);\n\
           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|bad=0"]);
}

/// §6.19/§8.23: `parameter`/`localparam` enum types (body and header)
/// and a `typedef struct`'s embedded enum install their members in the
/// class scope. Two classes declaring the same member names resolve
/// their own values bare and scoped; before, the flat design-wide bare
/// table silently gave both classes one class's values.
#[test]
fn anon_enum_parameter_and_typedef_struct_forms() {
    let lines = run(
        "class a1; parameter enum {PA=3, PB} P = PA;\n\
           localparam enum {LA=5, LB} LP = LA;\n\
           function int f(); return PB + LB; endfunction endclass\n\
         class a2; parameter enum {PA=30, PB} P = PA;\n\
           function int f(); return PB; endfunction endclass\n\
         class a3 #(parameter enum {HA=7, HB} HP = HA);\n\
           function int f(); return HB; endfunction endclass\n\
         class b1; typedef struct { enum {T0=2, T1} st; int x; } t_t; t_t t;\n\
           function int f(); return T1; endfunction endclass\n\
         class b2; typedef struct { enum {T0=20, T1} st; int x; } t_t; t_t t;\n\
           function int f(); return T1; endfunction endclass\n\
         module top;\n\
           initial begin\n\
             a1 o1 = new(); a2 o2 = new(); a3 o3 = new(); b1 p1 = new(); b2 p2 = new();\n\
             $display(\"T|%0d %0d %0d %0d %0d %0d %0d %0d %0d\",\n\
                      o1.f(), o2.f(), o3.f(), p1.f(), p2.f(),\n\
                      a1::PB, a2::PB, b1::T1, b2::T1);\n\
           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|10 31 8 3 21 4 31 3 21"]);
}

/// §6.19.2: a name-range member (`R[3]` declares `R0`, `R1`, `R2`) is
/// legal in a constraint and bare in a method; a method-local struct's
/// embedded anonymous enum installs its members in the block scope.
#[test]
fn anon_enum_name_range_and_method_local_struct() {
    let lines = run(
        "class c;\n\
           rand enum {R0, R[3]} r;\n\
           constraint cr { r == R1; }\n\
           function int f(); return R2; endfunction\n\
           function int g();\n\
             struct { enum {U0=4, U1} u; int y; } loc;\n\
             loc.u = U1;\n\
             return U1;\n\
           endfunction\n\
         endclass\n\
         module top;\n\
           initial begin\n\
             c o = new();\n\
             void'(o.randomize());\n\
             $display(\"T|%0d %0d %0d %0d\", o.f(), o.r, c::R1, o.g());\n\
           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|3 2 2 5"]);
}

/// §6.19.2: literal enum name ranges declare their expanded names in
/// classes, packages, modules, and procedural blocks.
#[test]
fn anon_enum_name_ranges_declare_expanded_names() {
    let lines = run(
        "package p;\n\
           typedef enum {U[3]} ut;\n\
         endpackage\n\
         class c;\n\
           rand enum {R[3]} r;\n\
           constraint cr { r == R2; }\n\
           function int f(); return R1; endfunction\n\
         endclass\n\
         class d;\n\
           typedef enum {S[3]} st;\n\
           rand st s;\n\
           constraint cs { s == S2; }\n\
           function int f(); return S1; endfunction\n\
         endclass\n\
         class pc;\n\
           rand p::ut u;\n\
           constraint cu { u == U2; }\n\
         endclass\n\
         module top;\n\
           enum {T[3]} t;\n\
           initial begin\n\
             c o = new(); d q = new(); pc w = new();\n\
             void'(o.randomize()); void'(q.randomize()); void'(w.randomize());\n\
             t = T2;\n\
             $display(\"T|%0d %0d %0d %0d %0d %0d %0d\", o.f(), o.r, c::R2,\n\
                      q.f(), q.s, w.u, t);\n\
             begin\n\
               enum {B[3]} b;\n\
               b = B2;\n\
               $display(\"T|%0d %0d\", b, B1);\n\
             end\n\
           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|1 2 2 1 2 2 2", "T|2 1"]);
}

/// §6.19/§18.3: the body-`localparam` seed is visible to the
/// constraint solver, not just to methods: `constraint { scale ==
/// HIGH; }` pins `scale` to 6, the `localparam`-seeded value.
#[test]
fn anon_enum_body_localparam_in_constraint() {
    let lines = run(
        "class cfg #(int W = 8);\n\
           localparam int K = 5;\n\
           rand enum logic [W-1:0] { LOW = K, HIGH } scale;\n\
           constraint ch { scale == HIGH; }\n\
         endclass\n\
         module top;\n\
           initial begin\n\
             cfg c = new();\n\
             int bad = 0;\n\
             repeat (10) begin\n\
               void'(c.randomize());\n\
               if (c.scale != 6) bad++;\n\
             end\n\
             $display(\"T|bad=%0d\", bad);\n\
           end\n\
         endmodule\n",
    );
    assert_eq!(lines, ["T|bad=0"]);
}

/// KNOWN GAP (§8.25): a non-default specialization's anonymous-enum
/// member values still come from the DEFAULT specialization. Here
/// `cfg#(16)` should see `LOW = 16`, `HIGH = 17` (its `K` is its
/// `W`), but the bare member, the scoped `cfg#(16)::HIGH`, and the
/// `randomize()` domain all read the default `cfg#(8)` values
/// `{8, 9}` — the domain is registered once under `cfg::scale` in
/// the default constant scope, the same limitation typedef enums
/// already had. This test pins the actual behavior so the gap is
/// visible; flip it to `17`/`17`/`17` when per-specialization
/// enum scopes land.
#[test]
fn anon_enum_non_default_specialization_uses_default_values() {
    let lines = run(
        "class cfg #(int W = 8);\n\
           localparam int K = W;\n\
           rand enum logic [15:0] { LOW = K, HIGH } scale;\n\
           constraint ch { scale == HIGH; }\n\
           function int f(); return HIGH; endfunction\n\
         endclass\n\
         module top;\n\
           initial begin\n\
             cfg #(16) c16 = new();\n\
             cfg #(8) c8 = new();\n\
             void'(c16.randomize()); void'(c8.randomize());\n\
             $display(\"T|%0d %0d %0d %0d %0d %0d\", c16.scale, c16.f(),\n\
                      cfg#(16)::HIGH, c8.scale, c8.f(), cfg#(8)::HIGH);\n\
           end\n\
         endmodule\n",
    );
    // Actual (gap): c16 reads the default specialization's 9, not 17.
    assert_eq!(lines, ["T|9 9 9 9 9 9"]);
}

/// §6.19, §8.23: `C::MEMBER` names the members of an enum written in a
/// class's `parameter`, `localparam` or parameter port, inherited ones
/// included, and the members of a ranged one (`R[3]`). A name the class
/// doesn't declare is still an error.
#[test]
fn enum_members_of_parameters_are_members_of_the_class() {
    let classes = "class a1; parameter enum {PA=3, PB} P = PA;\n\
           localparam enum {LA=5, LB} LP = LA; endclass\n\
         class a2 extends a1; endclass\n\
         class a3 #(parameter enum {HA=7, HB} HP = HA); endclass\n\
         class a4; localparam enum {R[3]=1} RP = R0; endclass\n";
    let lines = run(&format!(
        "{classes}module top;\n\
           initial begin\n\
             $display(\"T|%0d %0d %0d %0d %0d\", a1::PB, a1::LB, a2::PB, a3#()::HB, a4::R2);\n\
           end\n\
         endmodule\n"
    ));
    assert_eq!(lines, ["T|4 6 4 8 3"]);
    let e = simulate(
        &format!("{classes}module top; initial $display(a1::PC); endmodule\n"),
        1000,
    )
    .err()
    .expect("PC is not declared");
    assert!(e.contains("'PC' is not a member of class 'a1'"), "{e}");
}

/// §18.3: explicit constraints intersect the named values of a random enum.
#[test]
fn sparse_enum_scalar_domains() {
    for condition in [
        "op > IDLE",
        "op inside {[1:7]}",
        "op dist {[1:7] := 1}",
        "enable -> op > IDLE",
        "op == n",
    ] {
        let src = format!(
            r#"
module top;
  typedef enum bit [2:0] {{IDLE=0, READ=1, WRITE=2, FLUSH=5}} op_t;
  class C;
    rand op_t op; rand bit [2:0] n; bit enable = 1;
    constraint c {{ {condition}; n > 0; }}
  endclass
  class E; rand op_t op = FLUSH; constraint c {{ op == 3; }} endclass
  C c; E e; int bad, ok;
  initial begin
    c = new; e = new;
    repeat (64) begin
      if (!c.randomize() || !(c.op inside {{READ, WRITE, FLUSH}})) bad++;
    end
    ok = e.randomize();
    $display("T|%0d %0d %0d", bad, ok, e.op);
  end
endmodule
"#
        );
        assert_eq!(run(&src), ["T|0 0 5"], "{condition}");
    }
}
