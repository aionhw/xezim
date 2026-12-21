//! §8.26.6.2 / §8.26.6.3: an interface class that inherits one parameter
//! name from two different base classes, or from two specializations of one
//! class, must declare that name itself. The reference simulator rejects both
//! and accepts the diamond through one specialization.

use xezim::simulate;

#[test]
fn conflicting_inherited_type_parameter() {
    let src = r#"
module class_tb ();
  interface class ic1#(type T = logic);
    pure virtual function void fn1(T a);
  endclass
  interface class ic2#(type T = logic);
    pure virtual function void fn2(T a);
  endclass
  interface class ic3#(type TYPE = logic) extends ic1#(TYPE), ic2#(TYPE);
  endclass
endmodule
"#;
    assert!(simulate(src, 10).is_err());
    let src = r#"
module class_tb ();
  interface class ibase#(type T = logic);
    pure virtual function void fn(T val);
  endclass
  interface class ic1 extends ibase#(bit);
    pure virtual function void fn1();
  endclass
  interface class ic2 extends ibase#(string);
    pure virtual function void fn2();
  endclass
  interface class ic3 extends ic1, ic2;
    pure virtual function void fn3();
  endclass
endmodule
"#;
    assert!(simulate(src, 10).is_err());
}

#[test]
fn resolved_inherited_type_parameter() {
    let src = r#"
module class_tb ();
  interface class ibase#(type T = logic);
    pure virtual function void fn(T val);
  endclass
  interface class ic1 extends ibase#(bit);
    pure virtual function void fn1();
  endclass
  interface class ic2 extends ibase#(bit);
    pure virtual function void fn2();
  endclass
  interface class ic3 extends ic1, ic2;
    pure virtual function void fn3();
  endclass
  interface class ic4#(type T = int) extends ic1, ibase#(string);
  endclass
  class impl implements ic3;
    virtual function void fn(bit val); $display("I|%b", val); endfunction
    virtual function void fn1(); endfunction
    virtual function void fn2(); endfunction
    virtual function void fn3(); endfunction
  endclass
  initial begin
    impl o = new;
    o.fn(1'b1);
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("one specialization is legal");
    assert!(
        sim.output.iter().any(|o| o.message == "I|1"),
        "{:?}",
        sim.output
    );
}

// §8.26.6.3: a fully-parameterized diamond that reuses the same type name T
// through two different intermediate classes is legal when the leaf class
// declares T itself (issue #476).
#[test]
fn parameterized_diamond_redeclares_type() {
    let src = r#"
module class_tb ();
  interface class ibase#(type T);
    pure virtual function T get();
  endclass
  interface class ic1#(type T) extends ibase#(T);
  endclass
  interface class ic2#(type T) extends ibase#(T);
  endclass
  // Diamond: both ic1 and ic2 (and ibase) contribute T; ic3 declares it.
  interface class ic3#(type T) extends ic1#(T), ic2#(T);
  endclass
  class impl#(type T) implements ic3#(T);
    virtual function T get(); return 42; endfunction
  endclass
  initial begin
    impl#(int) o = new;
    $display("T|476|%0d", o.get());
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("parameterized diamond with redeclaration is legal");
    assert!(
        sim.output.iter().any(|o| o.message == "T|476|42"),
        "{:?}",
        sim.output
    );
}

// §8.26.6.2: distinct parameter names from different bases (T vs U) do not
// collide when the leaf specializes both bases (issue #477).
#[test]
fn distinct_parameter_names_across_bases() {
    let src = r#"
module class_tb ();
  interface class ic1#(type T);
    pure virtual function T get();
  endclass
  interface class ic2#(int U);
    pure virtual function int get();
  endclass
  interface class ic3 extends ic1#(int), ic2#(42);
  endclass
  class impl implements ic3;
    virtual function int get(); return 42; endfunction
  endclass
  initial begin
    impl o = new;
    $display("T|477|%0d", o.get());
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("distinct parameter names across bases are legal");
    assert!(
        sim.output.iter().any(|o| o.message == "T|477|42"),
        "{:?}",
        sim.output
    );
}

// §8.26.6.2: redeclaring the conflicting name with a typedef in the subclass
// resolves it. The bases' own type parameter T stays visible in their bodies;
// a concrete class implementing the resolved interface gets both methods with
// TYPE substituted.
#[test]
fn typedef_in_subclass_resolves_conflicting_type_parameter() {
    let src = r#"
module class_tb ();
  interface class ic1#(type T = logic);
    pure virtual function void fn1(T a);
  endclass
  interface class ic2#(type T = logic);
    pure virtual function void fn2(T a);
  endclass
  interface class ic3#(type TYPE = logic) extends ic1#(TYPE), ic2#(TYPE);
    typedef TYPE T;
  endclass
  class impl implements ic3#(int);
    virtual function void fn1(int a); $display("I|fn1 %0d", a); endfunction
    virtual function void fn2(int a); $display("I|fn2 %0d", a); endfunction
  endclass
  initial begin
    impl o = new;
    ic3#(int) h = o;
    h.fn1(11);
    h.fn2(22);
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("typedef resolution is legal (§8.26.6.2)");
    let out: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        out.contains(&"I|fn1 11") && out.contains(&"I|fn2 22"),
        "{out:?}"
    );
}

// §8.26.6.2: the resolution holds when the two bases' defaults for the
// conflicting name differ, and when the subclass specializes the bases with
// different types and redeclares the name itself.
#[test]
fn typedef_resolution_with_conflicting_defaults_and_specializations() {
    let src = r#"
module class_tb ();
  interface class ic1#(type T = logic);
    pure virtual function void fn1(T a);
  endclass
  interface class ic2#(type T = bit);
    pure virtual function void fn2(T a);
  endclass
  interface class ic3#(type TYPE = int) extends ic1#(TYPE), ic2#(TYPE);
    typedef TYPE T;
  endclass
  interface class ic4 extends ic1#(int), ic2#(string);
    typedef int T;
  endclass
  class impl3 implements ic3;
    virtual function void fn1(int a); $display("I|3 fn1 %0d", a); endfunction
    virtual function void fn2(int a); $display("I|3 fn2 %0d", a); endfunction
  endclass
  class impl4 implements ic4;
    virtual function void fn1(int a); $display("I|4 fn1 %0d", a); endfunction
    virtual function void fn2(string a); $display("I|4 fn2 %s", a); endfunction
  endclass
  initial begin
    impl3 o3 = new;
    impl4 o4 = new;
    o3.fn1(1);
    o3.fn2(2);
    o4.fn1(3);
    o4.fn2("four");
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("conflicting defaults resolve in the subclass");
    let out: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    for want in ["I|3 fn1 1", "I|3 fn2 2", "I|4 fn1 3", "I|4 fn2 four"] {
        assert!(out.contains(&want), "missing {want}: {out:?}");
    }
}

// §8.26.3: an implemented interface's typedef does not enter a concrete
// class's scope unqualified, even though the interface's own methods may
// use it.
#[test]
fn implemented_interface_typedef_stays_out_of_scope() {
    let src = r#"
module class_tb ();
  interface class I;
    typedef int t1;
    pure virtual function void f(t1 a);
  endclass
  class C implements I;
    t1 x;
    virtual function void f(int a); endfunction
  endclass
  initial $display("I|unreachable");
endmodule
"#;
    assert!(
        simulate(src, 10).is_err(),
        "implemented interface typedef must not leak unqualified (§8.26.3)"
    );
}

// §8.26.2/§8.26.3: an interface class inherits typedefs from EVERY
// extended base, including the second and later ones (which the parser
// folds into `implements`); only a concrete implementing class is barred
// from naming them unqualified.
#[test]
fn interface_class_inherits_typedef_from_second_base() {
    let src = r#"
module class_tb ();
  interface class I1;
    typedef int t1;
    pure virtual function void f1(t1 x);
  endclass
  interface class I2;
    typedef int t2;
    pure virtual function void f2(t2 x);
  endclass
  interface class I3 extends I1, I2;
    pure virtual function void f(t2 x);
  endclass
  class impl implements I3;
    virtual function void f1(int x); endfunction
    virtual function void f2(int x); endfunction
    virtual function void f(int x); $display("I|f %0d", x); endfunction
  endclass
  initial begin
    impl o = new;
    o.f(6);
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("second base's typedef is inherited (§8.26.2)");
    assert!(
        sim.output.iter().any(|o| o.message == "I|f 6"),
        "{:?}",
        sim.output
    );
}

// §8.26.6.1: extending two interface classes whose same-named methods have
// conflicting return types is an error, including through the
// extends/implements split; redeclaring the method resolves it.
#[test]
fn conflicting_inherited_method_return_types() {
    let src = r#"
module class_tb ();
  interface class I1;
    pure virtual function int f();
  endclass
  interface class I2;
    pure virtual function bit f();
  endclass
  interface class I3 extends I1, I2;
  endclass
endmodule
"#;
    assert!(simulate(src, 10).is_err());
    let src = r#"
module class_tb ();
  interface class I1;
    pure virtual function int f();
  endclass
  interface class I2;
    pure virtual function bit f();
  endclass
  class impl implements I1, I2;
    virtual function int f(); return 1; endfunction
  endclass
endmodule
"#;
    assert!(simulate(src, 10).is_err());
}

// §8.26.6.2: inheriting one typedef or parameter name from two different
// bases without redeclaring it is an error; the same name through one
// common ancestor (a diamond) is legal.
#[test]
fn conflicting_inherited_typedef_and_parameter() {
    for src in [
        r#"
module class_tb ();
  interface class I1; typedef int word_t; endclass
  interface class I2; typedef bit word_t; endclass
  interface class I3 extends I1, I2; endclass
endmodule
"#,
        r#"
module class_tb ();
  interface class I1; parameter int P = 1; endclass
  interface class I2; parameter int P = 2; endclass
  interface class I3 extends I1, I2; endclass
endmodule
"#,
    ] {
        assert!(simulate(src, 10).is_err(), "conflict must be rejected: {src}");
    }
    let src = r#"
module class_tb ();
  interface class I0;
    typedef int word_t;
    pure virtual function void f(word_t x);
  endclass
  interface class I1 extends I0; endclass
  interface class I2 extends I0; endclass
  interface class I3 extends I1, I2; endclass
  class impl implements I3;
    virtual function void f(int x); $display("I|f %0d", x); endfunction
  endclass
  initial begin
    impl o = new;
    o.f(4);
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("diamond through one ancestor is legal (§8.26.6.2)");
    assert!(
        sim.output.iter().any(|o| o.message == "I|f 4"),
        "{:?}",
        sim.output
    );
}

// §8.26.6.2/§6.18: the subclass's `typedef TYPE T;` redeclaration does not
// make an unrelated class's use of a global or method-local typedef `T`
// undeclared.
#[test]
fn typedef_redeclaration_does_not_shadow_global_or_local_typedef() {
    let src = r#"
typedef int T;
module class_tb ();
  interface class I1;
    typedef int T;
    pure virtual function void f1(T x);
  endclass
  interface class I2;
    typedef bit T;
    pure virtual function void f2(T x);
  endclass
  interface class I3 #(type TYPE = int) extends I1, I2;
    typedef TYPE T;
  endclass
  class C;
    T x;
    function void f();
      x = 5;
      $display("I|C %0d", x);
    endfunction
  endclass
  class D;
    function void g();
      typedef int T;
      T y;
      y = 9;
      $display("I|D %0d", y);
    endfunction
  endclass
  C c;
  D d;
  initial begin
    c = new;
    c.f();
    d = new;
    d.g();
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("global/local typedef T stays visible (§6.18)");
    let out: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(out.contains(&"I|C 5") && out.contains(&"I|D 9"), "{out:?}");
}

/// §6.20.1/§8.26.3: a module header type parameter is a declared type of
/// that module, visible to a class in its body even when an interface
/// class elsewhere declares a typedef of the same name.
#[test]
fn header_type_parameter_visible_to_body_class() {
    let src = r#"
interface class i1;
  typedef int t1;
  pure virtual function t1 f();
endclass
module top #(type t1 = int)();
  class c; t1 x; endclass
  initial begin
    c h = new();
    h.x = 3;
    $display("PASS x=%0d", h.x);
  end
endmodule
"#;
    let result = simulate(src, 10).expect("header type parameter must be visible");
    assert!(
        result.output.iter().any(|l| l.message == "PASS x=3"),
        "{:?}",
        result.output.iter().map(|l| &l.message).collect::<Vec<_>>()
    );
}

/// §8.26.3: an `implements` interface's typedef is not visible unqualified
/// in the implementing class. An unrelated module's same-named typedef
/// does not make it visible; a $unit typedef of that name does (the
/// reference then binds to the $unit declaration).
#[test]
fn implements_typedef_not_visible_despite_unrelated_module_typedef() {
    let unrelated = r#"
interface class i1;
  typedef int t1;
  pure virtual function t1 f();
endclass
module other; typedef int t1; t1 y; endmodule
class c implements i1;
  t1 x;
  virtual function int f(); return 1; endfunction
endclass
module top; other u(); initial begin c h = new(); $display("%0d", h.f()); end endmodule
"#;
    assert!(simulate(unrelated, 10).is_err());
    let unit = r#"
typedef int t1;
interface class i1;
  typedef int t1;
  pure virtual function t1 f();
endclass
class c implements i1;
  t1 x;
  virtual function int f(); return 1; endfunction
endclass
module top; initial begin c h = new(); $display("PASS %0d", h.f()); end endmodule
"#;
    let result = simulate(unit, 10).expect("$unit typedef must stay visible");
    assert!(result.output.iter().any(|l| l.message == "PASS 1"));
}
