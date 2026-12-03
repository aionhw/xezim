//! IEEE 1800-2023 §11.4.11, §10.9, §23.6, §7.4.2: unpacked-struct operands of
//! a conditional with an unknown predicate — a typed pattern, a path through
//! a generate block, a member of a struct-returning call — and a member
//! array with a negative bound copied through a class property (#1688).

fn t_lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100).expect("simulate");
    sim.output
        .iter()
        .map(|o| o.message.clone())
        .filter(|l| l.starts_with("T|") || l.contains("Fatal"))
        .collect()
}

/// §11.4.11: an ambiguous predicate snapshots both operands. A typed
/// pattern `T'{...}` takes the operand's place as an untyped pattern does;
/// it was taken for storage and the run stopped with a fatal error. Equal
/// operands give that value; differing unpacked structs give the type's
/// default (Table 7-1) as a whole, the LRM rule for a non-array aggregate
/// (the reference simulator merges them member by member instead).
#[test]
fn ambiguous_conditional_takes_typed_struct_patterns() {
    let lines = t_lines(
        r#"
module top;
  typedef struct { int a; real r; } rec_t;
  rec_t s, t;
  logic c;
  function automatic int f(rec_t p); return p.a; endfunction
  initial begin
    c = 1'bx;
    s = c ? rec_t'{a: 4, r: 2.0} : rec_t'{a: 4, r: 2.0};
    $display("T|equal|%0d %g", s.a, s.r);
    s = c ? rec_t'{a: 1, r: 2.0} : rec_t'{a: 1, r: 3.0};
    $display("T|differ|%0d %g", s.a, s.r);
    c = 1'bz;
    t = '{a: 7, r: 1.0};
    s = c ? t : rec_t'{a: 7, r: 1.0};
    $display("T|mixed|%0d %g", s.a, s.r);
    $display("T|formal|%0d", f(c ? rec_t'{a: 8, r: 1.0} : rec_t'{a: 8, r: 1.0}));
    c = 1'b1;
    s = c ? rec_t'{a: 5, r: 2.5} : rec_t'{a: 6, r: 3.0};
    $display("T|known|%0d %g", s.a, s.r);
  end
endmodule
"#,
    );
    assert_eq!(
        lines,
        [
            "T|equal|4 2",
            "T|differ|0 0",
            "T|mixed|7 1",
            "T|formal|8",
            "T|known|5 2.5"
        ]
    );
}

/// §23.6, §27.5, §11.4.11: a struct reached through a generate-block select
/// (`$root.top.gen[1].rec`, `top.gen[0].rec`) is storage of the struct's
/// type; its interior select hid the type and the run stopped.
#[test]
fn ambiguous_conditional_takes_generate_block_struct_paths() {
    let lines = t_lines(
        r#"
module top;
  typedef struct { int a; real r; } rec_t;
  logic c;
  rec_t s;
  for (genvar g = 0; g < 2; g++) begin : gen
    rec_t rec;
    initial rec = '{a: 10 + g, r: 1.5};
  end
  initial begin
    #1;
    c = 1'bx;
    s = c ? $root.top.gen[1].rec : $root.top.gen[1].rec;
    $display("T|equal|%0d %g", s.a, s.r);
    s = c ? top.gen[1].rec : top.gen[0].rec;
    $display("T|differ|%0d %g", s.a, s.r);
    c = 1;
    s = c ? $root.top.gen[1].rec : $root.top.gen[0].rec;
    $display("T|known|%0d %g", s.a, s.r);
  end
endmodule
"#,
    );
    assert_eq!(lines, ["T|equal|11 1.5", "T|differ|0 0", "T|known|11 1.5"]);
}

/// §11.4.11, §13.4.1: a member of a call returning an unpacked struct
/// (`make_outer(2).inner`) is a struct value, not a member of a class
/// handle the call returned; the call runs once per operand.
#[test]
fn conditional_takes_members_of_struct_returning_calls() {
    let lines = t_lines(
        r#"
module top;
  typedef struct { int a; real r; } rec_t;
  typedef struct { rec_t inner; int k; } outer_t;
  int calls;
  function automatic outer_t make_outer(int v);
    outer_t o; calls++; o.inner.a = v; o.inner.r = 0.5; o.k = 3; return o;
  endfunction
  logic c;
  rec_t s;
  initial begin
    c = 1'bx;
    s = c ? make_outer(2).inner : make_outer(2).inner;
    $display("T|ambiguous|%0d %g calls=%0d", s.a, s.r, calls);
    c = 1'b0;
    s = c ? make_outer(2).inner : make_outer(9).inner;
    $display("T|known|%0d %g calls=%0d", s.a, s.r, calls);
    s = make_outer(4).inner;
    $display("T|plain|%0d %g", s.a, s.r);
  end
endmodule
"#,
    );
    assert_eq!(
        lines,
        [
            "T|ambiguous|2 0.5 calls=2",
            "T|known|9 0.5 calls=3",
            "T|plain|4 0.5"
        ]
    );
}

/// §7.4.2, §10.6: copying a struct whose member array has a negative bound
/// (`int n[-1:1]`) into a class property copies element `n[-1]` too; the
/// element select was built from an unsigned literal and missed it.
#[test]
fn struct_class_property_copy_keeps_negative_member_bounds() {
    let lines = t_lines(
        r#"
module top;
  typedef struct { int n[-1:1]; int k; } rec_t;
  class C; rec_t p; endclass
  function automatic rec_t mk();
    rec_t r; r.n[-1] = 21; r.n[0] = 22; r.n[1] = 23; r.k = 24; return r;
  endfunction
  C o;
  rec_t t, u;
  initial begin
    o = new;
    t.n[-1] = 5; t.n[0] = 6; t.n[1] = 7; t.k = 8;
    o.p = t;
    $display("T|var|%0d %0d %0d %0d", o.p.n[-1], o.p.n[0], o.p.n[1], o.p.k);
    o.p = mk();
    $display("T|call|%0d %0d %0d %0d", o.p.n[-1], o.p.n[0], o.p.n[1], o.p.k);
    u = o.p;
    $display("T|back|%0d %0d %0d %0d", u.n[-1], u.n[0], u.n[1], u.k);
  end
endmodule
"#,
    );
    assert_eq!(
        lines,
        ["T|var|5 6 7 8", "T|call|21 22 23 24", "T|back|21 22 23 24"]
    );
}

/// §11.4.11, §13.5: a conditional actual of an unpacked-struct formal of a
/// function or a class method is the selected arm, or both arms merged
/// under an unknown predicate. Each member was read as `(c ? a : b).m`,
/// which read 0.
#[test]
fn struct_formals_take_conditional_actuals() {
    let lines = t_lines(
        r#"
module top;
  typedef struct { int a; real r; } rec_t;
  class K;
    function int g(rec_t p); return p.a; endfunction
  endclass
  logic c;
  rec_t t, u;
  K k;
  function automatic int f(rec_t p); return p.a; endfunction
  initial begin
    k = new;
    t = '{a: 3, r: 1.0}; u = '{a: 4, r: 1.0};
    c = 1;
    $display("T|vars|%0d %0d", f(c ? t : u), k.g(c ? t : u));
    c = 0;
    $display("T|patterns|%0d %0d", f(c ? rec_t'{a: 8, r: 1.0} : rec_t'{a: 9, r: 1.0}),
             k.g(c ? '{a: 8, r: 1.0} : '{a: 9, r: 1.0}));
    c = 1'bx;
    u = t;
    $display("T|ambiguous|%0d %0d", f(c ? t : u), k.g(c ? '{a: 8, r: 1.0} : '{a: 8, r: 1.0}));
  end
endmodule
"#,
    );
    assert_eq!(lines, ["T|vars|3 3", "T|patterns|9 9", "T|ambiguous|3 8"]);
}

/// §7.10.1, §11.4.11: `$` in a queue select of a conditional's structure
/// operand (`q[$]`) names the queue's last element; it read as an unbound
/// `$` and the operand read 0.
#[test]
fn conditional_struct_operand_selects_queue_end() {
    let lines = t_lines(
        r#"
module top;
  typedef struct { int a; real r; } rec_t;
  rec_t q[$], s, t;
  logic c;
  initial begin
    q.push_back('{a: 1, r: 0.5}); q.push_back('{a: 2, r: 1.5});
    t = '{a: 2, r: 1.5};
    c = 1;
    s = c ? q[$] : t;
    $display("T|known|%0d %g", s.a, s.r);
    c = 1'bx;
    s = c ? q[$] : t;
    $display("T|ambiguous|%0d %g", s.a, s.r);
    s = c ? q[$-1] : q[0];
    $display("T|ambiguous_end|%0d %g", s.a, s.r);
  end
endmodule
"#,
    );
    assert_eq!(
        lines,
        [
            "T|known|2 1.5",
            "T|ambiguous|2 1.5",
            "T|ambiguous_end|1 0.5"
        ]
    );
}
