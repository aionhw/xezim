//! IEEE 1800-2023 §8.25, §15.5: a class member, method formal, local or return
//! value declared with a type parameter is an event when the parameter is bound
//! to `event`. A trigger wakes the processes waiting for it, `triggered` reads
//! its state, and assigning it another event merges the two.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 1000).expect("simulate");
    sim.output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|line| line.starts_with("R "))
        .collect()
}

const CLASS: &str = r#"
class C #(type T = int);
  T m;
  task go(); ->m; endtask
  task nb(); ->>m; endtask
  task w(string s); @(m); $display("R %s %0t", s, $time); endtask
  task on(T a, string s); @(a); $display("R %s %0t", s, $time); endtask
  task loc();
    T l;
    fork
      begin @(l); $display("R local %0t", $time); end
      #1 ->l;
    join
  endtask
  function T get(); return m; endfunction
endclass
"#;

#[test]
fn a_type_parameter_property_is_an_event() {
    let src = format!(
        r#"
module top;
  typedef event ev_t;
  {CLASS}
  class D extends C#(event); endclass
  class H; C#(event) c; endclass
  C#(ev_t) a, b, t; D d; H h; event e;
  initial begin
    a = new; b = new; t = new; d = new; h = new; h.c = new;
    fork
      begin @(a.m); $display("R a %0t", $time); end
      begin @b.m; $display("R b %0t", $time); end
      begin wait (t.m.triggered); $display("R t %0t", $time); end
      begin @(h.c.m); $display("R h %0t", $time); end
      begin @(d.m); $display("R d %0t", $time); end
      begin
        #1 ->a.m;
        #1 b.go();
        #1 ->t.m;
        #1 ->h.c.m;
        #1 d.nb();
      end
    join
    fork
      a.w("method");
      a.on(b.m, "argument");
      begin
        #1 a.go();
        #1 ->b.m;
      end
    join
    a.loc();
    a.m = e;
    fork
      begin @(e); $display("R merged %0t", $time); end
      #1 ->a.m;
    join
    e = a.get();
    $display("R null %0d", a.m == null);
    a.m = null;
    $display("R null %0d", a.m == null);
  end
endmodule
"#
    );
    assert_eq!(
        lines(&src),
        [
            "R a 1",
            "R b 2",
            "R t 3",
            "R h 4",
            "R d 5",
            "R method 6",
            "R argument 7",
            "R local 8",
            "R merged 9",
            "R null 0",
            "R null 1",
        ]
    );
}

/// The parameter decides per object: `C#(int)` keeps an ordinary variable, and
/// `@` on it waits for a change of its value (§9.4.2).
#[test]
fn another_binding_of_the_parameter_stays_a_variable() {
    let src = format!(
        r#"
module top;
  {CLASS}
  typedef event ev_t;
  class DE extends C#(event); endclass
  class DI extends C#(int); endclass
  C#(int) i; C#(ev_t) e; DI di; DE de;
  initial begin
    i = new; di = new; i.m = 7; di.m = 8;
    $display("R %0d %0d", i.get(), di.get());
    e = new; de = new;
    fork
      begin @(i.m); $display("R i %0d %0t", i.m, $time); end
      begin @(di.m); $display("R di %0d %0t", di.m, $time); end
      begin @(e.m); $display("R e %0t", $time); end
      begin @(de.m); $display("R de %0t", $time); end
      begin
        #1 i.m = 3;
        #1 di.m = 4;
        #1 e.go();
        #1 de.go();
      end
    join
    $display("R %0d %0d", i.get(), di.get());
  end
endmodule
"#
    );
    assert_eq!(
        lines(&src),
        ["R 7 8", "R i 3 1", "R di 4 2", "R e 3", "R de 4", "R 3 4"]
    );
}

/// Static methods and tasks, output formals, array elements and typedefs of the
/// parameter; `D` binds one parameter to `event` and the other to `int`.
#[test]
fn an_event_argument_reaches_static_methods_and_elements() {
    let src = r#"
module top;
  typedef event ev_t;
  class C #(type T = int);
    typedef T alias_t;
    T m; alias_t al; T f[2];
    static task run(T a); @(a); $display("R static %0t", $time); endtask
    static function T id(T a); return a; endfunction
    task el(); @(f[1]); $display("R element %0t", $time); endtask
    task both(output T o); o = m; endtask
  endclass
  class D #(type U = int, type T = int) extends C#(U); T n; endclass
  C#(ev_t) c; D#(ev_t, int) d; event e;
  initial begin
    c = new; d = new; d.n = 5;
    fork C#(ev_t)::run(e); #1 ->e; join
    fork c.el(); #1 ->c.f[1]; join
    fork
      begin @(c.al); $display("R alias %0t", $time); end
      #1 ->c.al;
    join
    e = C#(ev_t)::id(c.m);
    $display("R same %0d %0d %0d", e == c.m, e == d.m, d.n);
    d.both(e);
    fork
      begin @(e); $display("R output %0t", $time); end
      #1 ->d.m;
    join
  end
endmodule
"#;
    assert_eq!(
        lines(src),
        [
            "R static 1",
            "R element 2",
            "R alias 3",
            "R same 1 0 5",
            "R output 4",
        ]
    );
}

/// A method compiled for objects of `extends C#(int)` is not reused for an
/// object of `extends C#(event)`, and the other way round.
#[test]
fn a_frequently_called_method_keeps_its_binding() {
    let src = r#"
module top;
  class C #(type T = int);
    T m; int k;
    function void set(T a); m = a; k++; endfunction
    function bit same(T a); return m == a; endfunction
  endclass
  class DI extends C#(int); endclass
  class DE extends C#(event); endclass
  DI i; DE e; event v, w; int s;
  initial begin
    i = new;
    for (int j = 0; j < 5000; j++) begin i.set(j); s += i.same(j); end
    $display("R %0d %0d %0d", s, i.k, i.m);
    e = new;
    for (int j = 0; j < 5000; j++) begin e.set(v); s += e.same(v); end
    $display("R %0d %0d %0d", s, e.k, e.same(w));
    fork
      begin @(v); $display("R woke %0t", $time); end
      #1 ->e.m;
    join
    for (int j = 0; j < 5000; j++) begin i.set(j + 1); s += i.same(j + 1); end
    $display("R %0d %0d %0d", s, i.k, i.m);
  end
endmodule
"#;
    assert_eq!(
        lines(src),
        ["R 5000 5000 4999", "R 10000 5000 0", "R woke 1", "R 15000 10000 5000"]
    );
}
