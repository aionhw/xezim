//! §23.9, §8.25: a method of a class without parameters reads its own class's
//! constants, whatever parameterized class calls it.

fn check(src: &str, expected: &[&str]) {
    let sim = xezim::simulate(src, 1000).unwrap_or_else(|e| panic!("{e}"));
    let got: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(got, expected);
}

#[test]
fn called_from_a_parameterized_class() {
    check(
        r#"
class plain;
  localparam int J = 5;
  localparam string N = "plain";
  localparam int A[2] = '{1, 2};
  localparam logic [3:0] V = 4'h9;
  function int read(); return J; endfunction
  static function int stat(); return J; endfunction
  function int dflt(int x = J); return x; endfunction
  function int echo(int x); return x; endfunction
  function int loop(); loop = 0; for (int i = 0; i < J; i++) loop++; endfunction
  function string name(); return N; endfunction
  function int elem(int i); return A[i]; endfunction
  function int part(); return V[3:2]; endfunction
endclass
class mid extends plain;
  function int inherited(); return J; endfunction
endclass
class one #(int W = 4);
  localparam int J = W + 100;
  localparam string N = "one";
  localparam int A[2] = '{71, 72};
  localparam logic [3:0] V = 4'h0;
  function void go(plain p, mid m);
    $display("read %0d %0d %0d", p.read(), m.read(), m.inherited());
    $display("static %0d %0d", p.stat(), plain::stat());
    $display("default %0d actual %0d loop %0d", p.dflt(), p.echo(J), p.loop());
    $display("string %s element %0d part %0d", p.name(), p.elem(1), p.part());
    $display("own %0d", J);
  endfunction
endclass
class par #(int J = 8);
  function int ask(plain p); return p.read(); endfunction
endclass
module top;
  plain p = new;
  mid m = new;
  one #(1) o = new;
  par #(77) q = new;
  initial begin
    o.go(p, m);
    $display("parameter %0d", q.ask(p));
    $finish;
  end
endmodule
"#,
        &[
            "read 5 5 5",
            "static 5 5",
            "default 5 actual 101 loop 5",
            "string plain element 2 part 2",
            "own 101",
            "parameter 5",
        ],
    );
}

/// The active specialization can also be that of a derived class, of the class
/// around a nested one, or of the called method while its actuals are read.
#[test]
fn beside_a_related_specialization() {
    check(
        r#"
class two #(int W = 4);
  localparam int J = W + 200;
  static function int echo(int x); return x; endfunction
endclass
class plain;
  localparam int J = 5;
  function int read(); return J; endfunction
  function int pass(); return two #(9)::echo(J); endfunction
endclass
class leaf #(int W = 4) extends plain;
  localparam int J = W + 300;
  function int own(); return J; endfunction
endclass
class outer #(int W = 4);
  localparam int J = W + 400;
  class inner;
    localparam int J = 11;
    function int read(); return J; endfunction
    function int around(); return W; endfunction
  endclass
  inner n = new;
  function void go();
    $display("nested %0d %0d", n.read(), n.around());
  endfunction
endclass
module top;
  plain p = new;
  leaf #(2) l = new;
  outer #(6) u = new;
  initial begin
    $display("actual %0d", p.pass());
    $display("base %0d derived %0d", l.read(), l.own());
    u.go();
    $finish;
  end
endmodule
"#,
        &["actual 5", "base 5 derived 302", "nested 11 6"],
    );
}

/// §6.20.4, §8.13: a constant that is computed from an inherited parameter.
#[test]
fn from_an_inherited_parameter() {
    check(
        r#"
class base #(int W = 4);
  localparam int J = W + 200;
endclass
class bound extends base #(3);
  localparam int J = W + 1;
  function int read(); return J; endfunction
endclass
class one #(int W = 4);
  localparam int J = W + 100;
  bound b = new;
  function int ask(); return b.read(); endfunction
endclass
module top;
  one #(1) o = new;
  bound b = new;
  initial begin
    $display("%0d %0d", o.ask(), b.read());
    $finish;
  end
endmodule
"#,
        &["4 4"],
    );
}

/// §8.25: the constants of a base class that a type parameter names are those
/// of the actual class.
#[test]
fn of_a_base_that_a_type_parameter_names() {
    check(
        r#"
class plain;
  localparam int J = 5;
  localparam int A[2] = '{1, 2};
  function int read(); return J * 10 + A[1]; endfunction
endclass
class other;
  localparam int J = 19;
  localparam int A[2] = '{7, 8};
  function int read(); return J * 10 + A[1]; endfunction
endclass
class G #(type T = plain) extends T;
  function int own(); return J; endfunction
endclass
class one #(int W = 4);
  localparam int J = W + 100;
  localparam int A[2] = '{71, 72};
  G #(other) g = new;
  G #() d = new;
  function void go();
    $display("%0d %0d, default %0d %0d", g.own(), g.read(), d.own(), d.read());
  endfunction
endclass
class none;
  G #(other) g = new;
  function int ask(); return g.own(); endfunction
endclass
module top;
  one #(1) o = new;
  none n = new;
  initial begin
    o.go();
    $display("%0d", n.ask());
    $finish;
  end
endmodule
"#,
        &["19 198, default 5 52", "19"],
    );
}
