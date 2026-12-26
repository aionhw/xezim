//! §8.14/§8.16/§6.13/§13.4.1: a member selected on a call result resolves
//! against the callee's DECLARED return type, not the returned object's
//! dynamic class. A subclass-only method after a base-typed link, any
//! member of a `void` result, and any member of a scalar result are
//! compile errors; a non-virtual method after a base-typed link binds
//! statically to the base body. Legal chains (derived-first, virtual
//! override, covariant return) keep working.

use xezim::simulate;

fn out(src: &str) -> String {
    let sim = simulate(src, 100).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

fn must_fail(src: &str, needle: &str) {
    match simulate(src, 100) {
        Err(e) => assert!(e.contains(needle), "expected `{needle}` in: {e}"),
        Ok(sim) => panic!(
            "must be rejected, ran with output: {:?}",
            sim.output.iter().map(|o| &o.message).collect::<Vec<_>>()
        ),
    }
}

const CLASSES: &str = r#"
class base_txn;
  int addr;
  function base_txn set_addr(int a); addr = a; return this; endfunction
  function base_txn self(); return this; endfunction
  function void who(); $display("WHO base"); endfunction
  virtual function base_txn vself(); return this; endfunction
endclass
class ext_txn extends base_txn;
  int qos;
  function ext_txn set_qos(int q); qos = q; return this; endfunction
  function void who(); $display("WHO ext"); endfunction
  virtual function ext_txn vself(); return this; endfunction
endclass
class cfg;
  int v;
  function void set_v_void(int x); v = x; endfunction
  function int get_v(); return v; endfunction
  function cfg set_v(int x); v = x; return this; endfunction
endclass
"#;

#[test]
fn base_then_derived_chain_rejected() {
    must_fail(
        &format!(
            "{CLASSES}\nmodule top;\n  initial begin\n    ext_txn e;\n    e = new();\n    void'(e.set_addr(99).set_qos(3));\n  end\nendmodule\n"
        ),
        "no member 'set_qos' in class 'base_txn'",
    );
}

#[test]
fn chain_through_void_and_scalar_rejected() {
    must_fail(
        &format!(
            "{CLASSES}\nmodule top;\n  initial begin\n    cfg c;\n    c = new();\n    void'(c.set_v_void(1).set_v(2));\n  end\nendmodule\n"
        ),
        "void result",
    );
    must_fail(
        &format!(
            "{CLASSES}\nmodule top;\n  initial begin\n    cfg c;\n    c = new();\n    void'(c.get_v().set_v(2));\n  end\nendmodule\n"
        ),
        "scalar call result",
    );
}

#[test]
fn nonvirtual_chain_dispatches_statically() {
    let o = out(&format!(
        "{CLASSES}\nmodule top;\n  initial begin\n    ext_txn e;\n    base_txn b;\n    e = new();\n    b = e;\n    e.self().who();\n    b.who();\n    void'(e.set_qos(3).set_addr(99));\n    void'(e.vself().set_qos(4));\n    $display(\"ADDR=%0d QOS=%0d\", e.addr, e.qos);\n  end\nendmodule\n"
    ));
    assert_eq!(o.matches("WHO base").count(), 2, "output:\n{o}");
    assert!(
        !o.lines().any(|l| l.trim() == "WHO ext"),
        "output:\n{o}"
    );
    assert!(o.contains("ADDR=99 QOS=4"), "output:\n{o}");
}

#[test]
fn legal_chain_shapes_not_rejected() {
    // A type-parameter base (the UVM register-sequence shape), a queue
    // typedef return, and a class header parameter selected through a
    // chain are all legal; the check must stay silent on each.
    let o = out(r#"
class base;
  function void base_method(); $display("BASE_METHOD"); endfunction
endclass
class mix #(type B = base) extends B;
  function mix#(B) self(); return this; endfunction
endclass
typedef int q_t[$];
class holder;
  function q_t get_q(); q_t q; q.push_back(1); return q; endfunction
endclass
class box #(int W = 8);
  function box#(W) self(); return this; endfunction
endclass
module top;
  initial begin
    mix#(base) m;
    holder h;
    box#(8) b;
    m = new();
    h = new();
    b = new();
    m.self().base_method();
    $display("QSIZE=%0d W=%0d", h.get_q().size(), b.self().W);
  end
endmodule
"#);
    assert!(o.contains("BASE_METHOD"), "output:\n{o}");
    assert!(o.contains("QSIZE=1 W=8"), "output:\n{o}");
}

#[test]
fn covariant_chain_binds_by_receiver_declared_type() {
    // `b` is base-typed and holds an ext_txn: vself() is virtual (dynamic
    // body, covariant ext_txn return in the override) but the declared
    // return type seen through `b` is base_txn, so who() binds to base.
    // Through `e` the declared return is ext_txn and who() binds to ext.
    let o = out(&format!(
        "{CLASSES}\nmodule top;\n  initial begin\n    ext_txn e;\n    base_txn b;\n    e = new();\n    b = e;\n    b.vself().who();\n    (b.vself()).who();\n    e.vself().who();\n  end\nendmodule\n"
    ));
    assert_eq!(o.matches("WHO base").count(), 2, "output:\n{o}");
    assert_eq!(o.matches("WHO ext").count(), 1, "output:\n{o}");
}

#[test]
fn type_param_shadowing_typedef_not_rejected() {
    // The type parameter `data_t` shadows the global typedef of the same
    // name; `b.get()` returns pkt, so `.addr` is legal.
    let o = out(r#"
typedef int data_t;
class pkt; int addr; endclass
class box #(type data_t = int);
  data_t v;
  function data_t get(); return v; endfunction
endclass
module top;
  initial begin
    box#(pkt) b;
    b = new();
    b.v = new();
    b.v.addr = 42;
    $display("ADDR=%0d", b.get().addr);
  end
endmodule
"#);
    assert!(o.contains("ADDR=42"), "output:\n{o}");
}

#[test]
fn collection_receiver_not_element_class() {
    // `q.pop_front()` is the queue built-in returning a fifo handle,
    // not fifo::pop_front; `.n` on its result is legal.
    let o = out(r#"
class fifo;
  int n;
  function int pop_front(); return n; endfunction
endclass
module top;
  initial begin
    fifo q[$];
    fifo f;
    f = new();
    f.n = 5;
    q.push_back(f);
    $display("N=%0d", q.pop_front().n);
  end
endmodule
"#);
    assert!(o.contains("N=5"), "output:\n{o}");
}

#[test]
fn sibling_block_name_reuse_not_rejected() {
    // One name, two types in sibling blocks: the flat locals map must
    // mark it unknown, not type the first use by the second declaration.
    let o = out(&format!(
        "{CLASSES}\nmodule top;\n  initial begin\n    begin ext_txn t; t = new(); void'(t.vself().set_qos(4)); $display(\"Q=%0d\", t.qos); end\n    begin base_txn t; t = new(); end\n  end\nendmodule\n"
    ));
    assert!(o.contains("Q=4"), "output:\n{o}");
}

#[test]
fn collection_routes_not_element_class() {
    // Queue property used inside its class, queue formal, dotted queue
    // path, and a module-level queue: pop_front is the built-in.
    let o = out(r#"
class fifo;
  int n;
  function int pop_front(); return n; endfunction
endclass
class owner;
  fifo q[$];
  function int take(); return q.pop_front().n; endfunction
endclass
module top;
  fifo mq[$];
  function automatic int take_ref(ref fifo q[$]); return q.pop_front().n; endfunction
  initial begin
    owner o;
    fifo f;
    o = new();
    f = new();
    f.n = 5;
    o.q.push_back(f);
    o.q.push_back(f);
    o.q.push_back(f);
    mq.push_back(f);
    $display("A=%0d B=%0d C=%0d D=%0d", o.take(), take_ref(o.q),
             o.q.pop_front().n, mq.pop_front().n);
  end
endmodule
"#);
    // C (dotted queue path) reads 0 on the unmodified baseline too: a
    // pre-existing runtime gap, not a rejection; only non-rejection is
    // asserted for that route.
    assert!(o.contains("A=5 B=5"), "output:\n{o}");
    assert!(o.contains("D=5"), "output:\n{o}");
}

#[test]
fn static_collection_and_this_queue_not_element_class() {
    let o = out(r#"
class item;
  int n;
  function int pop_front(); return 0; endfunction
endclass
class holder;
  static item q[$];
  function int get();
    item f;
    f = new();
    f.n = 5;
    q.push_back(f);
    return q.pop_front().n;
  endfunction
  function int take() ; return this.q.pop_front().n; endfunction
endclass
module top;
  initial begin
    holder h;
    item f;
    h = new();
    $display("G=%0d", h.get());
    f = new();
    f.n = 7;
    h.q.push_back(f);
    $display("T=%0d", h.take());
  end
endmodule
"#);
    assert!(o.contains("G=5"), "output:\n{o}");
    assert!(o.contains("T=7"), "output:\n{o}");
}

#[test]
fn same_type_sibling_blocks_keep_checks() {
    // Same name, same type in sibling blocks: not ambiguous, so the
    // local-member visibility check still applies.
    must_fail(
        r#"
class item; local int secret; endclass
module top;
  initial begin
    begin item x; x = new; end
    begin item x; x = new; x.secret = 5; end
  end
endmodule
"#,
        "secret",
    );
}

#[test]
fn builtin_and_enum_members_through_chain_not_rejected() {
    // §18.6.2: pre_randomize/post_randomize are built in even without an
    // override. §6.19: an enum literal declared in the class is
    // selectable through a handle, including a call result.
    let o = out(r#"
class t;
  rand int v;
  typedef enum {IDLE, BUSY} st_e;
  function t self(); return this; endfunction
endclass
module top;
  initial begin
    t h;
    int x;
    h = new;
    h.self().pre_randomize();
    h.self().post_randomize();
    x = h.self().BUSY;
    $display("X=%0d", x);
  end
endmodule
"#);
    assert!(o.contains("X=1"), "output:\n{o}");
}

#[test]
fn inherited_property_and_loop_var_not_typed_by_outer_name() {
    // §8.14: an inherited property shadows a same-name module signal.
    // §12.7.1: a for-loop init declaration shadows an outer name inside
    // the loop. Neither legal chain may be typed by the outer name.
    let o = out(r#"
class a; function a me(); return this; endfunction endclass
class b; int only_b; b nxt; function b me(); return this; endfunction endclass
class base; b obj; endclass
class ext extends base;
  function void f(); obj = new; obj.me().only_b = 7; endfunction
endclass
module top;
  a obj;
  a n;
  initial begin
    ext e;
    b head;
    e = new;
    e.f();
    head = new;
    head.only_b = 42;
    for (b n = head; n != null; n = n.nxt)
      $display("A=%0d B=%0d", e.obj.only_b, n.me().only_b);
  end
endmodule
"#);
    assert!(o.contains("A=7 B=42"), "output:\n{o}");
}

#[test]
fn block_local_shadow_does_not_type_outer_use() {
    // A block-local declaration shadows the module name only inside its
    // block; the use after the block keeps the outer declared type.
    let o = out(r#"
class a; function a me(); return this; endfunction endclass
class b; int only_b; function b me(); return this; endfunction endclass
module top;
  b obj;
  initial begin
    obj = new;
    begin : blk
      a obj;
      obj = new;
    end
    obj.me().only_b = 9;
    $display("V=%0d", obj.only_b);
  end
endmodule
"#);
    assert!(o.contains("V=9"), "output:\n{o}");
}

#[test]
fn inherited_typedef_return_type_resolved() {
    // §8.14: a typedef inherited from a base class names the return
    // type of a derived class's method.
    let o = out(r#"
class other; int only_other; function other me(); return this; endfunction endclass
class base; typedef other cfg_t; endclass
class ext extends base;
  function cfg_t make(); cfg_t o; o = new; return o; endfunction
endclass
module top;
  initial begin
    ext e;
    e = new;
    e.make().me().only_other = 4;
    $display("DONE");
  end
endmodule
"#);
    assert!(o.contains("DONE"), "output:\n{o}");
}

#[test]
fn local_member_through_indexed_element_rejected() {
    // §8.18: indexing a collection property does not launder the
    // element class's local/protected members.
    must_fail(
        r#"
class c; local int secret; endclass
class holder; c items[2]; endclass
module top;
  initial begin
    holder h;
    h = new;
    h.items[0] = new;
    h.items[0].secret = 1;
  end
endmodule
"#,
        "secret",
    );
    must_fail(
        r#"
class c; protected int secret; endclass
class holder; c items[$]; endclass
module top;
  initial begin
    holder h;
    c t;
    h = new;
    t = new;
    h.items.push_back(t);
    h.items[0].secret = 1;
  end
endmodule
"#,
        "secret",
    );
}

#[test]
fn property_receiver_nonvirtual_dispatches_statically() {
    // §8.14: a non-virtual method through a base-typed property binds
    // to the base body, in dotted and parenthesized forms; a virtual
    // method still dispatches dynamically.
    let o = out(r#"
class base;
  function void who(); $display("WHO base"); endfunction
  virtual function void vwho(); $display("VWHO base"); endfunction
endclass
class ext extends base;
  function void who(); $display("WHO ext"); endfunction
  virtual function void vwho(); $display("VWHO ext"); endfunction
endclass
class wrap; base p; endclass
module top;
  initial begin
    wrap w;
    ext e;
    w = new;
    e = new;
    w.p = e;
    w.p.who();
    (w.p).who();
    w.p.vwho();
  end
endmodule
"#);
    assert_eq!(o.matches("WHO base").count(), 2, "output:\n{o}");
    assert!(
        !o.lines().any(|l| l.trim() == "WHO ext"),
        "output:\n{o}"
    );
    assert!(o.contains("VWHO ext"), "output:\n{o}");
}

#[test]
fn nested_shadow_dual_typing_deep_chain_and_visibility() {
    // A block-local shadow types neither a deep chain nor a plain
    // member access outside its block (§12.7.1, §8.14, §8.18).
    let o = out(r#"
class a;
  int x;
  function a self(); return this; endfunction
  function a get(); return this; endfunction
endclass
class b;
  local int x;
  function b self(); return this; endfunction
  function b get(); return this; endfunction
endclass
module top;
  a h;
  initial begin
    h = new;
    begin b h; h = new; end
    h.self().get().x = 4;
    h.x = 5;
    $display("V=%0d", h.x);
  end
endmodule
"#);
    assert!(o.contains("V=5"), "output:\n{o}");
}

#[test]
fn indexed_property_shadows_module_collection() {
    // A collection property of `this` shadows a same-name module
    // collection for the element-class visibility check (§8.14).
    let o = out(r#"
class p; int secret; endclass
class q; local int secret; endclass
class c;
  p items[1];
  function void f();
    items[0] = new;
    items[0].secret = 5;
    $display("V=%0d", items[0].secret);
  endfunction
endclass
module top;
  q items[1];
  initial begin c h; h = new; h.f(); end
endmodule
"#);
    assert!(o.contains("V=5"), "output:\n{o}");
}

#[test]
fn struct_property_receiver_dispatches_statically() {
    // §8.14: a non-virtual method on a handle stored in a struct
    // property binds to the member's declared class, even when a
    // same-name module struct declares a derived member.
    let o = out(r#"
class base; function void who(); $display("WHO base"); endfunction endclass
class ext extends base; function void who(); $display("WHO ext"); endfunction endclass
typedef struct { base c; } hb_t;
typedef struct { ext c; } hd_t;
class top_c;
  hb_t h;
  function void go();
    ext d;
    d = new;
    h.c = d;
    h.c.who();
    (h.c).who();
    this.h.c.who();
  endfunction
endclass
module top;
  hd_t h;
  initial begin top_c t; t = new; t.go(); end
endmodule
"#);
    assert_eq!(o.matches("WHO base").count(), 3, "output:\n{o}");
    assert!(!o.lines().any(|l| l.trim() == "WHO ext"), "output:\n{o}");
}

#[test]
fn for_init_shadow_does_not_type_const_write() {
    // A for-init declaration shadows the module name only in the loop;
    // the write after it is typed by the module declaration (§8.19).
    let o = out(r#"
class cfg; int v; endclass
class other; const int v = 1; other nxt; endclass
module top;
  cfg h;
  initial begin
    h = new;
    for (other h = new; h != null; h = h.nxt) ;
    h.v = 5;
    $display("V=%0d", h.v);
  end
endmodule
"#);
    assert!(o.contains("V=5"), "output:\n{o}");
}


#[test]
fn illegal_use_inside_shadow_still_rejected() {
    // Lexical scoping cuts both ways: inside the shadow, the inner
    // declaration types the use, so const/local enforcement applies
    // (§8.18, §8.19); sibling blocks do not poison each other.
    must_fail(
        r#"
class c; const int k = 5; endclass
class d; int k; endclass
class e;
  d x;
  function void f();
    begin c x; x = new; x.k = 1; end
  endfunction
endclass
module top;
  initial begin e h; h = new; h.f(); end
endmodule
"#,
        "const",
    );
    must_fail(
        r#"
class c; local int s; endclass
class d; int s; endclass
class e;
  d x;
  function void f();
    begin c x; x = new; x.s = 2; end
  endfunction
endclass
module top;
  initial begin e h; h = new; h.f(); end
endmodule
"#,
        "local",
    );
    must_fail(
        r#"
class c; const int k = 5; endclass
class d; int k; endclass
module top;
  initial begin
    begin d x; x = new; end
    begin c x; x = new; x.k = 1; end
  end
endmodule
"#,
        "const",
    );
}

#[test]
fn multidim_and_type_param_elements_not_typed_as_element_class() {
    // One index into a multi-dimensional collection still leaves a
    // collection (§7.4.5), and a type-parameter element must not
    // resolve to a global class of the same name (§8.25).
    let o = out(r#"
class fifo;
  int id;
  local function int size(); return 99; endfunction
  function fifo pop_front(); return this; endfunction
endclass
class holder;
  fifo qq[$][$];
  function int n(); return qq[0].size(); endfunction
  function int f();
    fifo t;
    t = new;
    t.id = 7;
    qq[0].push_back(t);
    return qq[0].pop_front().id;
  endfunction
endclass
class t; local int x; endclass
class p; int x; endclass
class box #(type t = p);
  t items[$];
  function int get(); return items[0].x; endfunction
endclass
class base #(type t = p); t item; endclass
class ext #(type t = p) extends base #(t);
  function int get(); return item.x; endfunction
endclass
module top;
  initial begin
    holder h;
    box #(p) b;
    ext #(p) e;
    p v;
    h = new;
    b = new;
    e = new;
    v = new;
    v.x = 5;
    b.items.push_back(v);
    e.item = v;
    $display("A=%0d B=%0d C=%0d D=%0d", h.n(), h.f(), b.get(), e.get());
  end
endmodule
"#);
    assert!(o.contains("A=0 B=7 C=5 D=5"), "output:\n{o}");
}

#[test]
fn type_param_formal_and_dotted_receiver_not_typed_as_global() {
    // A type parameter shadows a global class of the same name for
    // formals, dotted receivers and dispatch (§8.25).
    let o = out(r#"
class a; int a; endclass
class b; int b; endclass
class t; function a get(); a r; r = new; return r; endfunction endclass
class u;
  function b get(); b r; r = new; r.b = 5; return r; endfunction
  function void who(); $display("WHO u"); endfunction
endclass
class box #(type t = int);
  t item;
  function int f(t x); return x.get().b; endfunction
endclass
module top;
  initial begin
    box #(u) bx;
    u v;
    bx = new;
    v = new;
    bx.item = v;
    $display("V=%0d W=%0d", bx.f(v), bx.item.get().b);
    bx.item.who();
  end
endmodule
"#);
    assert!(o.contains("V=5 W=5"), "output:\n{o}");
    assert!(o.contains("WHO u"), "output:\n{o}");
}

#[test]
fn type_param_call_and_property_receivers_dispatch_dynamically() {
    // A receiver declared with a type parameter has no declared
    // class, on call-result, parenthesized, chained and in-class
    // paths alike (§8.25); dispatch stays dynamic.
    let o = out(r#"
class t; function void who(); $display("WHO t"); endfunction endclass
class u extends t; function void who(); $display("WHO u"); endfunction endclass
class box #(type t = int);
  t item;
  function t get(); return item; endfunction
  function box #(t) self(); return this; endfunction
  function void run(); get().who(); endfunction
endclass
module top;
  initial begin
    box #(u) bx;
    bx = new;
    bx.item = new;
    bx.item.who();
    bx.get().who();
    (bx.item).who();
    bx.self().item.who();
    bx.run();
  end
endmodule
"#);
    assert_eq!(o.matches("WHO u").count(), 5, "output:\n{o}");
    assert!(!o.lines().any(|l| l.trim() == "WHO t"), "output:\n{o}");
}

#[test]
fn inherited_type_param_return_dispatches_dynamically() {
    // An inherited method returning a type parameter, and a
    // class-local alias of one, have no declared class (§8.25).
    let o = out(r#"
class t; function void who(); $display("WHO t"); endfunction endclass
class u extends t; function void who(); $display("WHO u"); endfunction endclass
class box #(type t = int);
  typedef t elem_t;
  elem_t item;
  function t get(); return item; endfunction
  function elem_t get2(); return item; endfunction
endclass
class ubox extends box #(u); endclass
module top;
  initial begin
    ubox bx;
    u v;
    bx = new;
    v = new;
    bx.item = v;
    bx.get().who();
  end
endmodule
"#);
    assert_eq!(o.matches("WHO u").count(), 1, "output:\n{o}");
    assert!(!o.lines().any(|l| l.trim() == "WHO t"), "output:\n{o}");
}

#[test]
fn inherited_type_param_property_dispatches_dynamically() {
    // A subclass property declared with an inherited type parameter,
    // and a parenthesized in-class property, have no declared class
    // (§8.25).
    let o = out(r#"
class t; function void who(); $display("WHO t"); endfunction endclass
class u extends t; function void who(); $display("WHO u"); endfunction endclass
class box #(type t = int);
  t item;
  function void run(); (item).who(); endfunction
endclass
class ubox extends box #(u); t item2; endclass
module top;
  initial begin
    ubox b;
    u v;
    b = new;
    v = new;
    b.item = v;
    b.item2 = v;
    b.item2.who();
    b.run();
  end
endmodule
"#);
    assert_eq!(o.matches("WHO u").count(), 2, "output:\n{o}");
    assert!(!o.lines().any(|l| l.trim() == "WHO t"), "output:\n{o}");
}

#[test]
fn covariant_return_through_interface_not_rejected() {
    // An inherited covariant method wins over the interface
    // prototype it implements (§8.14, §8.26).
    let o = out(r#"
class base; int a; endclass
class sub extends base; int sub_only; endclass
interface class i; pure virtual function base get(); endclass
class b;
  virtual function sub get();
    sub s;
    s = new;
    s.sub_only = 7;
    return s;
  endfunction
endclass
class d extends b implements i; endclass
module top;
  initial begin d h; h = new; $display("V=%0d", h.get().sub_only); end
endmodule
"#);
    assert!(o.contains("V=7"), "output:\n{o}");
}

/// §8.14: a receiver inherits members through its full base chain.
#[test]
fn deep_return_class_retains_inherited_members() {
    let mut src = String::from("class c0; int prop; endclass\n");
    for i in 1..=129 {
        src.push_str(&format!("class c{i} extends c{}; endclass\n", i - 1));
    }
    src.push_str(
        "class Factory; function c129 make(); return null; endfunction endclass\n\
         module top; initial begin Factory f; int x; if (0) x=f.make().prop; \
         $display(\"ok\"); end endmodule",
    );
    assert_eq!(out(&src), "ok");
    must_fail(&src.replace(".prop;", ".missing;"), "no member 'missing'");
}
