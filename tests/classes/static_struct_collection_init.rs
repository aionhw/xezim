//! §7.2, §8.9, §10.9.1, §10.10: a static class property that holds unpacked
//! structs takes its initializer's member values, and so does a pattern
//! assigned to it later. The structs were stored as single packed values,
//! which no member read looks at: an `int` member read 0.
use xezim::simulate;

fn messages(src: &str) -> Vec<String> {
    let sim = simulate(src, 1_000).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

const TYPES: &str = r#"
  typedef struct { int a; string s; } st_t;
  typedef struct { st_t i; int v[2]; real r; } ns_t;
  int calls = 0;
  function automatic st_t mk(int a); calls++; mk.a = a; mk.s = "mk"; endfunction
"#;

#[test]
fn static_struct_collections_take_their_initializers() {
    let msgs = messages(&format!(
        r#"module t;{TYPES}
  class C;
    static st_t q[$] = '{{'{{1,"q0"}}, '{{s:"q1", a:2}}}};
    static st_t d[] = '{{'{{3,"d0"}}, '{{4,"d1"}}}};
    static st_t f[1:0] = '{{'{{5,"f1"}}, '{{6,"f0"}}}};
    static st_t k[3] = '{{1:'{{7,"k1"}}, default:'{{8,"kd"}}}};
    static st_t m[string] = '{{"x":'{{9,"mx"}}}};
    static st_t c[$] = {{q, st_t'{{10,"c2"}}}};
    static st_t n[$] = '{{2{{mk(11)}}}};
    static st_t one = '{{12,"one"}};
    static st_t call = mk(13);
    static ns_t w[$] = '{{'{{'{{14,"w"}}, '{{15,16}}, 1.5}}}};
  endclass
  initial begin
    $display("%p %p", C::q, C::d);
    $display("%0d%s %0d%s", C::f[1].a, C::f[1].s, C::f[0].a, C::f[0].s);
    $display("%0d%s %0d%s", C::k[0].a, C::k[0].s, C::k[1].a, C::k[1].s);
    $display("%0d%s", C::m["x"].a, C::m["x"].s);
    $display("%0d %0d%s %0d%s", C::c.size(), C::c[1].a, C::c[1].s, C::c[2].a, C::c[2].s);
    $display("%0d %0d%s %0d", C::n.size(), C::n[1].a, C::n[1].s, calls);
    $display("%0d%s %0d%s", C::one.a, C::one.s, C::call.a, C::call.s);
    $display("%0d%s %0d %0.1f", C::w[0].i.a, C::w[0].i.s, C::w[0].v[1], C::w[0].r);
  end
endmodule"#
    ));
    assert_eq!(
        msgs,
        [
            r#"'{'{a:1, s:"q0"}, '{a:2, s:"q1"}} '{'{a:3, s:"d0"}, '{a:4, s:"d1"}}"#,
            "5f1 6f0",
            "8kd 7k1",
            "9mx",
            "3 2q1 10c2",
            "2 11mk 2",
            "12one 13mk",
            "14w 16 1.5",
        ]
    );
}

/// §8.25: each specialization initializes its own.
#[test]
fn specialized_static_struct_collections_take_their_initializers() {
    let msgs = messages(&format!(
        r#"module t;{TYPES}
  class P #(type E = int, int N = 1);
    typedef struct {{ E e; int n; }} el_t;
    static el_t q[$] = '{{'{{5,N}}, '{{6,N+1}}}};
    static el_t f[2] = '{{'{{7,N}}, '{{8,N+2}}}};
    static el_t m[int] = '{{3:'{{9,N}}}};
    static st_t c[$] = {{st_t'{{N,"c"}}}};
    static st_t one = '{{N,"one"}};
    static st_t r[$];
    static function void set(); r = '{{'{{N,"r"}}}}; r = {{r, st_t'{{N+1,"s"}}}}; endfunction
  endclass
  `define SHOW(T) \
    $display("%0d/%0d %0d/%0d", T::q[1].e, T::q[1].n, T::f[1].e, T::f[1].n); \
    $display("%0d/%0d", T::m[3].e, T::m[3].n); \
    T::set(); $display("%p %0d%s %p", T::c, T::one.a, T::one.s, T::r);
  initial begin `SHOW(P#(byte, 3)) `SHOW(P#(int, 7)) end
endmodule"#
    ));
    assert_eq!(
        msgs,
        [
            "6/4 8/5",
            "9/3",
            r#"'{'{a:3, s:"c"}} 3one '{'{a:3, s:"r"}, '{a:4, s:"s"}}"#,
            "6/8 8/9",
            "9/7",
            r#"'{'{a:7, s:"c"}} 7one '{'{a:7, s:"r"}, '{a:8, s:"s"}}"#,
        ]
    );
}

/// The same values assigned as a pattern: through the bare name in a method,
/// the class scope and an object. A local of the same name is not the static.
#[test]
fn patterns_assigned_to_static_struct_collections() {
    let msgs = messages(&format!(
        r#"module t;{TYPES}
  class C;
    static st_t q[$], d[];
    static function void set(); q = '{{'{{1,"a"}}, '{{2,"b"}}}}; d = '{{'{{3,"c"}}}}; endfunction
    static function void swap(); q = {{q[1], q[0]}}; endfunction
    static function void loc(); st_t q[$]; q = '{{'{{9,"l"}}}}; $display("%p", q); endfunction
  endclass
  class E extends C; function void inh(); q = '{{'{{4,"e"}}}}; endfunction endclass
  E e = new;
  initial begin
    C::set(); $display("%p %p", C::q, C::d);
    C::swap(); C::loc(); $display("%p", C::q);
    e.inh(); $display("%p", C::q);
    C::q = '{{'{{5,"s"}}, '{{6,"t"}}}}; $display("%p", C::q);
    e.q = '{{'{{7,"h"}}}}; $display("%p", C::q);
  end
endmodule"#
    ));
    assert_eq!(
        msgs,
        [
            r#"'{'{a:1, s:"a"}, '{a:2, s:"b"}} '{'{a:3, s:"c"}}"#,
            r#"'{'{a:9, s:"l"}}"#,
            r#"'{'{a:2, s:"b"}, '{a:1, s:"a"}}"#,
            r#"'{'{a:4, s:"e"}}"#,
            r#"'{'{a:5, s:"s"}, '{a:6, s:"t"}}"#,
            r#"'{'{a:7, s:"h"}}"#,
        ]
    );
}
