//! §8.11, §8.23, §8.25, §20.6.1: `$typename` of a class property named
//! through `this`, `super` or a class scope, and of a property whose shape
//! only its object knows: an array sized by a class parameter, a queue, a
//! dynamic or an associative array. All of these printed `logic` or `int`.
use xezim::simulate;

fn messages(body: &str) -> Vec<String> {
    let sim = simulate(body, 1_000).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

const CLASSES: &str = r#"
  typedef logic [7:0] by_t;
  class B; static int bs[7:4]; static int one; int bd[7:4]; endclass
  class C #(int N = 3) extends B;
    int d[7:4]; int x; by_t v; string str; int q[$]; int y[]; int a[string];
    int p[N]; int pr[N:1]; logic [7:0] p2[2][N];
    static int sd[7:4]; static by_t sv; static int sp[N]; static int sq[$];
    function void show();
      $display("%s %s %s", $typename(this.d), $typename(this.d[5]), $typename(this.sd));
      $display("%s %s %s", $typename(this.x), $typename(this.v), $typename(this.str));
      $display("%s %s", $typename(super.bd), $typename(this.bd));
      $display("%s %s", $typename(p), $typename(this.p));
      $display("%s %s %s %s", $typename(q), $typename(this.q), $typename(y), $typename(a));
    endfunction
  endclass
  typedef C#(5) c5_t;
"#;

#[test]
fn typename_through_this_and_super() {
    let msgs = messages(&format!(
        "module t;{CLASSES} C#(3) c; initial begin c = new; c.show(); end endmodule"
    ));
    assert_eq!(
        msgs,
        [
            "int$[7:4] int int$[7:4]",
            "int reg[7:0] string",
            "int$[7:4] int$[7:4]",
            "int$[0:2] int$[0:2]",
            "int$[$] int$[$] int$[] int$[string]",
        ]
    );
}

#[test]
fn typename_through_a_class_scope() {
    let msgs = messages(&format!(
        r#"module t;{CLASSES}
  initial begin
    $display("%s %s", $typename(B::bs), $typename(B::one));
    $display("%s %s %s", $typename(C#(3)::sd), $typename(C#(3)::sd[5]), $typename(C#(3)::sv));
    $display("%s %s", $typename(C#(5)::sp), $typename(C#(3)::sp));
    $display("%s %s", $typename(c5_t::sd), $typename(c5_t::sp));
    $display("%s %s", $typename(C#(3)::bs), $typename(C#(3)::sq));
  end
endmodule"#
    ));
    assert_eq!(
        msgs,
        [
            "int$[7:4] int",
            "int$[7:4] int reg[7:0]",
            "int$[0:4] int$[0:2]",
            "int$[7:4] int$[0:4]",
            "int$[7:4] int$[$]",
        ]
    );
}

#[test]
fn typename_of_object_shaped_properties() {
    let msgs = messages(&format!(
        r#"module t;{CLASSES} C#(3) c; C#(5) c5;
  initial begin
    c = new; c5 = new;
    $display("%s %s %s", $typename(c.p), $typename(c5.p), $typename(c.p[1]));
    $display("%s %s", $typename(c.pr), $typename(c5.pr));
    $display("%s", $typename(c5.p2));
    $display("%s %s %s", $typename(c.q), $typename(c.y), $typename(c.a));
    $display("%s %s", $typename(c5.sp), $typename(c.sq));
  end
endmodule"#
    ));
    assert_eq!(
        msgs,
        [
            "int$[0:2] int$[0:4] int",
            "int$[3:1] int$[5:1]",
            "logic[7:0]$[0:1][0:4]",
            "int$[$] int$[] int$[string]",
            "int$[0:4] int$[$]",
        ]
    );
}

/// §8.25, §20.6.1: type queries depend on the declared specialization,
/// even before construction and with two instances of the same class.
#[test]
fn property_type_and_packed_range_follow_specialization() {
    let msgs = messages(r#"
module top;
  class C #(int N = 3, type T = int);
    logic [N-1:0] pw;
    T data;
    function void show();
      $display("%s %s %s %s", $typename(this.pw), $typename(this.data),
               $typename(pw), $typename(data));
    endfunction
  endclass
  C#(5, byte) c;
  C#(7, shortint) b;
  initial begin
    $display("%s %s %s %s", $typename(c.pw), $typename(c.data),
             $typename(b.pw), $typename(b.data));
    c = new; b = new;
    c.show(); b.show();
  end
endmodule"#);
    assert_eq!(msgs, [
        "reg[4:0] byte reg[6:0] shortint",
        "reg[4:0] byte reg[4:0] byte",
        "reg[6:0] shortint reg[6:0] shortint",
    ]);
}

#[test]
fn associative_property_retains_its_integral_key() {
    let msgs = messages(r#"
module top;
  class C;
    int m[int]; int n[byte]; static int s[shortint];
  endclass
  C c;
  initial begin
    c = new;
    $display("%s %s %s %s", $typename(c.m), $typename(c.n),
             $typename(C::s), $typename(c.n[1]));
  end
endmodule"#);
    assert_eq!(msgs, ["int$[int] int$[byte] int$[shortint] int"]);
}
