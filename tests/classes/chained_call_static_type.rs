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
    assert!(!o.contains("WHO ext"), "output:\n{o}");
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
