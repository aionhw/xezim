//! IEEE 1800 §6.18/§6.22.1/§8.23/§8.25: a class-local typedef is an alias
//! for its target type, so a specialization argument written with the bare
//! typedef name inside a method of the declaring class (`box#(T)`) is the
//! same specialization as the target written out (`box#(int)`), sharing its
//! statics. When two classes declare a same-named typedef with different
//! targets, each method's bare name must resolve in its own class scope:
//! the two specializations stay distinct, and neither is a third
//! specialization keyed by the bare name alone. The virtual-interface form
//! (`typedef virtual mst_if vif;` in one agent class, `typedef virtual
//! slv_if vif;` in another, each used as `cfg_db#(vif)`) is the
//! user-visible shape: set under the explicit type, get through the
//! class-local typedef.

fn lines(src: &str, top: &str) -> Vec<String> {
    xezim::simulate_multi(
        &[src.to_string()],
        1000,
        Some(top),
        &[],
        &[],
        None,
        false,
        None,
        None,
        &[],
        &[],
        None,
        &[],
        0,
        u64::MAX,
        None,
        &[],
        None,
        None,
        None,
        None,
        false,
    )
    .expect("sim")
    .output
    .iter()
    .map(|o| o.message.clone())
    .collect()
}

const BOX: &str = r#"
class box #(type T);
  static int tag;
  static function void set_tag(int v); tag = v; endfunction
  static function int get_tag(); return tag; endfunction
endclass
"#;

/// `typedef int T` in A and `typedef longint T` in B: `box#(T)` in each
/// class's method is `box#(int)` / `box#(longint)` respectively.
#[test]
fn same_named_class_typedef_spec_args_resolve_in_class_scope() {
    let src = format!(
        r#"{BOX}
class A;
  typedef int T;
  function void mark(); box#(T)::set_tag(11); endfunction
  function int read(); return box#(T)::get_tag(); endfunction
endclass
class B;
  typedef longint T;
  function void mark(); box#(T)::set_tag(22); endfunction
  function int read(); return box#(T)::get_tag(); endfunction
endclass
module top;
  initial begin
    A a = new;
    B b = new;
    a.mark();
    b.mark();
    $display("A=%0d B=%0d int=%0d longint=%0d",
      a.read(), b.read(), box#(int)::get_tag(), box#(longint)::get_tag());
    if (a.read() == 11 && b.read() == 22
        && box#(int)::get_tag() == 11 && box#(longint)::get_tag() == 22)
      $display("PASS");
    else
      $display("FAIL");
    $finish;
  end
endmodule
"#
    );
    let out = lines(&src, "top");
    assert!(out.iter().any(|l| l.contains("PASS")), "{out:?}");
    assert!(!out.iter().any(|l| l.contains("FAIL")), "{out:?}");
}

/// The agent shape: same-named virtual-interface typedefs in two classes,
/// set through the explicit type, read back through each class's typedef.
#[test]
fn same_named_vif_typedef_spec_args_resolve_in_class_scope() {
    let src = format!(
        r#"{BOX}
interface mst_if; logic sig; endinterface
interface slv_if; logic sig; endinterface
class master_agent;
  typedef virtual mst_if vif;
  function int read(); return box#(vif)::get_tag(); endfunction
endclass
class slave_agent;
  typedef virtual slv_if vif;
  function int read(); return box#(vif)::get_tag(); endfunction
endclass
module top;
  initial begin
    master_agent m = new;
    slave_agent s = new;
    box#(virtual mst_if)::set_tag(11);
    box#(virtual slv_if)::set_tag(22);
    $display("master=%0d slave=%0d", m.read(), s.read());
    if (m.read() == 11 && s.read() == 22)
      $display("PASS");
    else
      $display("FAIL");
    $finish;
  end
endmodule
"#
    );
    let out = lines(&src, "top");
    assert!(out.iter().any(|l| l.contains("PASS")), "{out:?}");
    assert!(!out.iter().any(|l| l.contains("FAIL")), "{out:?}");
}

/// An inherited typedef resolves through the base class, and a type
/// parameter of the enclosing class hides a base class's same-named
/// typedef (§8.25): `box#(T)` there follows the parameter binding.
#[test]
fn inherited_typedef_and_type_param_shadow() {
    let src = format!(
        r#"{BOX}
class base;
  typedef int T;
endclass
class derived extends base;
  function void mark(); box#(T)::set_tag(33); endfunction
endclass
class other;
  typedef longint T;
  function int read(); return box#(T)::get_tag(); endfunction
endclass
class paramd #(type T = longint) extends base;
  function void mark(); box#(T)::set_tag(44); endfunction
endclass
module top;
  initial begin
    derived d = new;
    other o = new;
    paramd p = new;
    d.mark();
    $display("int=%0d other=%0d", box#(int)::get_tag(), o.read());
    p.mark();
    $display("longint=%0d int2=%0d", box#(longint)::get_tag(), box#(int)::get_tag());
    if (box#(int)::get_tag() == 33 && box#(longint)::get_tag() == 44)
      $display("PASS");
    else
      $display("FAIL");
    $finish;
  end
endmodule
"#
    );
    let out = lines(&src, "top");
    assert!(out.iter().any(|l| l.contains("PASS")), "{out:?}");
    assert!(!out.iter().any(|l| l.contains("FAIL")), "{out:?}");
}

/// Colliding unpacked-array typedefs: `typedef int T[4]` in A and
/// `typedef longint T` in B (and `typedef int T[8]` in C) are three
/// distinct type arguments; none collapses onto `box#(int)`.
#[test]
fn unpacked_array_typedef_collision_keeps_dimensions() {
    let src = format!(
        r#"{BOX}
class A;
  typedef int T[4];
  function void mark(); box#(T)::set_tag(11); endfunction
  function int read(); return box#(T)::get_tag(); endfunction
endclass
class B;
  typedef longint T;
  function void mark(); box#(T)::set_tag(22); endfunction
  function int read(); return box#(T)::get_tag(); endfunction
endclass
class C;
  typedef int T[8];
  function void mark(); box#(T)::set_tag(33); endfunction
  function int read(); return box#(T)::get_tag(); endfunction
endclass
module top;
  initial begin
    A a = new;
    B b = new;
    C c = new;
    a.mark();
    b.mark();
    c.mark();
    $display("A=%0d B=%0d C=%0d int=%0d longint=%0d",
      a.read(), b.read(), c.read(),
      box#(int)::get_tag(), box#(longint)::get_tag());
    if (a.read() == 11 && b.read() == 22 && c.read() == 33
        && box#(int)::get_tag() == 0 && box#(longint)::get_tag() == 22)
      $display("PASS");
    else
      $display("FAIL");
    $finish;
  end
endmodule
"#
    );
    let out = lines(&src, "top");
    assert!(out.iter().any(|l| l.contains("PASS")), "{out:?}");
    assert!(!out.iter().any(|l| l.contains("FAIL")), "{out:?}");
}

/// Vector and signed-atom typedefs canonicalize like their targets, with
/// no unrelated class needed to open the gate: `typedef logic [7:0] T`
/// vs `typedef logic [15:0] T`, and `typedef int unsigned T` vs
/// `typedef int T`.
#[test]
fn vector_and_signed_atom_typedef_collisions() {
    let src = format!(
        r#"{BOX}
class A;
  typedef logic [7:0] T;
  function void mark(); box#(T)::set_tag(11); endfunction
  function int read(); return box#(T)::get_tag(); endfunction
endclass
class B;
  typedef logic [15:0] T;
  function void mark(); box#(T)::set_tag(22); endfunction
  function int read(); return box#(T)::get_tag(); endfunction
endclass
class C;
  typedef int unsigned T;
  function void mark(); box#(T)::set_tag(33); endfunction
  function int read(); return box#(T)::get_tag(); endfunction
endclass
class D;
  typedef int T;
  function int read(); return box#(T)::get_tag(); endfunction
endclass
module top;
  initial begin
    A a = new;
    B b = new;
    C c = new;
    D d = new;
    a.mark();
    b.mark();
    c.mark();
    $display("A=%0d B=%0d C=%0d D=%0d l8=%0d l16=%0d uint=%0d int=%0d",
      a.read(), b.read(), c.read(), d.read(),
      box#(logic [7:0])::get_tag(), box#(logic [15:0])::get_tag(),
      box#(int unsigned)::get_tag(), box#(int)::get_tag());
    if (a.read() == 11 && b.read() == 22 && c.read() == 33
        && box#(logic [7:0])::get_tag() == 11
        && box#(logic [15:0])::get_tag() == 22
        && box#(int unsigned)::get_tag() == 33
        && box#(int)::get_tag() == 0 && d.read() == 0)
      $display("PASS");
    else
      $display("FAIL");
    $finish;
  end
endmodule
"#
    );
    let out = lines(&src, "top");
    assert!(out.iter().any(|l| l.contains("PASS")), "{out:?}");
    assert!(!out.iter().any(|l| l.contains("FAIL")), "{out:?}");
}

/// Classes inside packages, including same-named `pkg1::agent` /
/// `pkg2::agent` with same-named typedefs of different targets.
#[test]
fn package_classes_and_same_named_package_agents() {
    let src = format!(
        r#"{BOX}
interface mst_if; logic sig; endinterface
interface slv_if; logic sig; endinterface
package pkg1;
  class agent;
    typedef virtual mst_if vif;
    typedef int T;
    function int read_vif(); return box#(vif)::get_tag(); endfunction
    function void mark(); box#(T)::set_tag(11); endfunction
  endclass
endpackage
package pkg2;
  class agent;
    typedef virtual slv_if vif;
    typedef longint T;
    function int read_vif(); return box#(vif)::get_tag(); endfunction
    function void mark(); box#(T)::set_tag(22); endfunction
  endclass
endpackage
module top;
  initial begin
    pkg1::agent a = new;
    pkg2::agent b = new;
    box#(virtual mst_if)::set_tag(11);
    box#(virtual slv_if)::set_tag(22);
    a.mark();
    b.mark();
    $display("a_vif=%0d b_vif=%0d int=%0d longint=%0d",
      a.read_vif(), b.read_vif(),
      box#(int)::get_tag(), box#(longint)::get_tag());
    if (a.read_vif() == 11 && b.read_vif() == 22
        && box#(int)::get_tag() == 11 && box#(longint)::get_tag() == 22)
      $display("PASS");
    else
      $display("FAIL");
    $finish;
  end
endmodule
"#
    );
    let out = lines(&src, "top");
    assert!(out.iter().any(|l| l.contains("PASS")), "{out:?}");
    assert!(!out.iter().any(|l| l.contains("FAIL")), "{out:?}");
}

/// Parameterized, modport-qualified virtual interface typedef matched
/// against the explicit type; explicit qualified `box#(master_agent::vif)`
/// from outside; static and out-of-block methods.
#[test]
fn param_modport_vif_qualified_static_and_out_of_block() {
    let src = format!(
        r#"{BOX}
interface mst_if #(parameter W = 8)();
  logic [W-1:0] data;
  modport mp(output data);
endinterface
interface slv_if; logic sig; endinterface
class master_agent;
  typedef virtual mst_if#(8).mp vif;
  typedef int T;
  static function void mark_static(); box#(T)::set_tag(44); endfunction
  extern function int read_vif();
endclass
function int master_agent::read_vif();
  return box#(vif)::get_tag();
endfunction
class slave_agent;
  typedef virtual slv_if vif;
  function int read_vif(); return box#(vif)::get_tag(); endfunction
endclass
module top;
  initial begin
    master_agent m = new;
    slave_agent s = new;
    box#(virtual mst_if#(8).mp)::set_tag(11);
    box#(virtual slv_if)::set_tag(22);
    master_agent::mark_static();
    $display("master=%0d slave=%0d qualified=%0d int=%0d",
      m.read_vif(), s.read_vif(),
      box#(master_agent::vif)::get_tag(), box#(int)::get_tag());
    if (m.read_vif() == 11 && s.read_vif() == 22
        && box#(master_agent::vif)::get_tag() == 11
        && box#(int)::get_tag() == 44)
      $display("PASS");
    else
      $display("FAIL");
    $finish;
  end
endmodule
"#
    );
    let out = lines(&src, "top");
    assert!(out.iter().any(|l| l.contains("PASS")), "{out:?}");
    assert!(!out.iter().any(|l| l.contains("FAIL")), "{out:?}");
}

/// Packed-vector and unsigned-atom collisions with NO plain-atom typedef
/// anywhere to open the gate by leaf: `bit [7:0]` vs `bit [15:0]`, and
/// `int unsigned` vs `longint unsigned`. Also an instance property of
/// `box#(T)` type, not only static calls.
#[test]
fn bit_vector_and_unsigned_atom_collisions_without_a_plain_atom() {
    let src = format!(
        r#"{BOX}
class A;
  typedef bit [7:0] T;
  box#(T) h;
  function void mark(); box#(T)::set_tag(11); endfunction
  function int read(); return box#(T)::get_tag(); endfunction
endclass
class B;
  typedef bit [15:0] T;
  function void mark(); box#(T)::set_tag(22); endfunction
  function int read(); return box#(T)::get_tag(); endfunction
endclass
class C;
  typedef int unsigned T;
  function void mark(); box#(T)::set_tag(33); endfunction
  function int read(); return box#(T)::get_tag(); endfunction
endclass
class D;
  typedef longint unsigned T;
  function void mark(); box#(T)::set_tag(44); endfunction
  function int read(); return box#(T)::get_tag(); endfunction
endclass
module top;
  initial begin
    A a = new;
    B b = new;
    C c = new;
    D d = new;
    a.mark();
    b.mark();
    c.mark();
    d.mark();
    a.h = new;
    a.h.tag = 55;
    $display("A=%0d B=%0d C=%0d D=%0d b8=%0d b16=%0d uint=%0d ubyte=%0d",
      a.read(), b.read(), c.read(), d.read(),
      box#(bit [7:0])::get_tag(), box#(bit [15:0])::get_tag(),
      box#(int unsigned)::get_tag(), box#(longint unsigned)::get_tag());
    if (a.read() == 55 && b.read() == 22 && c.read() == 33 && d.read() == 44
        && box#(bit [7:0])::get_tag() == 55
        && box#(bit [15:0])::get_tag() == 22
        && box#(int unsigned)::get_tag() == 33
        && box#(longint unsigned)::get_tag() == 44)
      $display("PASS");
    else
      $display("FAIL");
    $finish;
  end
endmodule
"#
    );
    let out = lines(&src, "top");
    assert!(out.iter().any(|l| l.contains("PASS")), "{out:?}");
    assert!(!out.iter().any(|l| l.contains("FAIL")), "{out:?}");
}

/// Same-named class-local typedefs of a class-scoped type
/// (`typedef R::elem_t et_t` in two classes, R bound differently):
/// the bare leaf in each method resolves in its own class scope.
#[test]
fn same_named_scoped_typedef_locals_resolve_in_class_scope() {
    let src = r#"
class holder #(type T = int);
  typedef T elem_t;
endclass
class A #(type R = holder#(byte));
  typedef R::elem_t et_t;
  function int width();
    et_t x;
    return $bits(x);
  endfunction
endclass
class B #(type R = holder#(longint));
  typedef R::elem_t et_t;
  function int width();
    et_t x;
    return $bits(x);
  endfunction
endclass
module top;
  initial begin
    A a = new;
    B b = new;
    $display("A=%0d B=%0d", a.width(), b.width());
    if (a.width() == 8 && b.width() == 64)
      $display("PASS");
    else
      $display("FAIL");
    $finish;
  end
endmodule
"#;
    let out = lines(src, "top");
    assert!(out.iter().any(|l| l.contains("PASS")), "{out:?}");
    assert!(!out.iter().any(|l| l.contains("FAIL")), "{out:?}");
}

/// An unpacked-array typedef in one `agent` must not contaminate a
/// same-named class in a package whose same-named typedef is scalar:
/// `pkg2::agent`'s `typedef longint T` is `longint`, not the
/// `longint[4]` the other `agent`'s `typedef int T[4]` dimensions
/// would synthesize — whichever of the two declares the unpacked
/// typedef, at compilation-unit scope or in its own package.
#[test]
fn unpacked_typedef_does_not_contaminate_same_named_package_class() {
    let src = format!(
        r#"{BOX}
class agent;
  typedef int T[4];
  function void mark(); box#(T)::set_tag(11); endfunction
  function int read(); return box#(T)::get_tag(); endfunction
endclass
package pkg1;
  class worker;
    typedef int T[4];
    function void mark(); box#(T)::set_tag(33); endfunction
    function int read(); return box#(T)::get_tag(); endfunction
  endclass
endpackage
package pkg2;
  class agent;
    typedef longint T;
    function void mark(); box#(T)::set_tag(22); endfunction
    function int read(); return box#(T)::get_tag(); endfunction
  endclass
  class worker;
    typedef byte T;
    function void mark(); box#(T)::set_tag(44); endfunction
    function int read(); return box#(T)::get_tag(); endfunction
  endclass
endpackage
module top;
  initial begin
    agent a = new;
    pkg2::agent b = new;
    pkg1::worker c = new;
    pkg2::worker d = new;
    a.mark();
    b.mark();
    $display("a=%0d b=%0d longint=%0d int=%0d",
      a.read(), b.read(), box#(longint)::get_tag(), box#(int)::get_tag());
    c.mark();
    d.mark();
    $display("c=%0d d=%0d byte=%0d", c.read(), d.read(), box#(byte)::get_tag());
    if (a.read() == 33 && b.read() == 22
        && box#(longint)::get_tag() == 22 && box#(int)::get_tag() == 0
        && c.read() == 33 && d.read() == 44 && box#(byte)::get_tag() == 44)
      $display("PASS");
    else
      $display("FAIL");
    $finish;
  end
endmodule
"#
    );
    let out = lines(&src, "top");
    assert!(out.iter().any(|l| l.contains("PASS")), "{out:?}");
    assert!(!out.iter().any(|l| l.contains("FAIL")), "{out:?}");
}
