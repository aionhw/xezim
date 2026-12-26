//! §7.2/§8.6/§8.11: a method call on a class handle stored in an
//! unpacked-struct member (`h.c.set_v(5)`, `o.h.c.set_v(3)`) binds `this`
//! to that handle. The flattened-path dispatch walked only class-handle
//! properties, so the struct member ended the walk at a null handle: the
//! plain-struct form fatalled on a null dereference and the
//! struct-in-class form silently lost the write, while direct member
//! access (`h.c.v`), a temp handle, an array-of-struct element and the
//! parenthesized receiver all worked.

use xezim::simulate;

fn out(src: &str) -> String {
    let sim = simulate(src, 100).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn struct_member_handle_method_binds_this() {
    let o = out(r#"
class cfg;
  int v;
  function cfg set_v(int x); v = x; return this; endfunction
  function int get_v(); return v; endfunction
endclass
typedef struct { cfg c; int n; } holder_t;
class outer;
  holder_t h;
  cfg inner;
  function new(); h.c = new(); inner = new(); endfunction
endclass
module top;
  initial begin
    holder_t h;
    holder_t hs[2];
    outer o;
    h.c = new();
    hs[0].c = new();
    o = new();
    void'(h.c.set_v(5).set_v(6));
    void'(o.h.c.set_v(3).set_v(4));
    void'(hs[0].c.set_v(7));
    void'(o.inner.set_v(8));
    $display("A=%0d B=%0d C=%0d D=%0d E=%0d",
             h.c.v, o.h.c.v, hs[0].c.get_v(), o.inner.v, h.c.get_v());
  end
endmodule
"#);
    assert!(
        o.contains("A=6 B=4 C=7 D=8 E=6"),
        "struct-member handle method call wrong:\n{o}"
    );
}

#[test]
fn module_scope_and_anonymous_struct_member_handle() {
    // §7.2: the struct variable may live at module scope, be anonymous,
    // or be an anonymous-struct property reached through an object.
    let o = out(r#"
class cfg;
  int v;
  function void set_v(int x); v = x; endfunction
endclass
typedef struct { cfg c; } holder_t;
class wrap;
  struct { cfg c; } h;
  holder_t t;
  function new(); h.c = new(); t.c = new(); endfunction
  function void f(); this.t.c.set_v(5); endfunction
endclass
module top;
  holder_t h;
  struct { cfg c; } a;
  initial begin
    wrap w;
    h.c = new();
    a.c = new();
    w = new();
    h.c.set_v(1);
    a.c.set_v(2);
    w.h.c.set_v(3);
    w.f();
    $display("A=%0d B=%0d C=%0d D=%0d", h.c.v, a.c.v, w.h.c.v, w.t.c.v);
  end
endmodule
"#);
    assert!(o.contains("A=1 B=2 C=3 D=5"), "output:\n{o}");
}
