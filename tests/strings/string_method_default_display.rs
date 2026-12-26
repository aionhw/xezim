//! IEEE 1800-2017 §21.2.1.2: an argument of a display task that no format
//! specification consumes is printed in its default format, and a string
//! value prints as text. The string methods `toupper`, `tolower` and
//! `substr` (§6.16.8 to §6.16.10) and an enumeration's `name` (§6.19.5.6,
//! with or without parentheses, §13.5.5) return `string`. xezim printed
//! their bytes as one decimal number.

use xezim::simulate;

fn messages(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).unwrap_or_else(|e| panic!("{e}"));
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn string_returning_methods_print_as_text_without_a_format() {
    let msgs = messages(
        r#"
module top;
  typedef enum {INIT, DECODE} st_e;
  st_e st = DECODE;
  string s = "IEEE";
  initial begin
    $display(s.tolower());
    $display(s.substr(1, 2));
    $display(s.toupper().tolower());
    $display(st.name());
    $display(st.name);
    $display("st=", st.name(), " len=", s.len());
    $display("[%s]", s.tolower());
  end
endmodule
"#,
    );
    assert_eq!(
        msgs,
        ["ieee", "EE", "ieee", "DECODE", "DECODE", "st=DECODE len=          4", "[ieee]"]
    );
}

#[test]
fn class_member_enum_name_prints_as_text() {
    let msgs = messages(
        r#"
class instruction;
  typedef enum {PUSH_A, PUSH_B} inst_t;
  rand inst_t inst;
endclass
module top;
  initial begin
    instruction req = new();
    req.inst = instruction::PUSH_B;
    $display(req.inst.name());
  end
endmodule
"#,
    );
    assert_eq!(msgs, ["PUSH_B"]);
}

/// A method of a class that returns `string` prints as text too: called
/// through a handle, a member handle, an array element or the class scope,
/// with or without parentheses, and when the return type is a typedef.
#[test]
fn class_method_results_print_as_text() {
    let msgs = messages(
        r#"
typedef string str_t;
class A;
  function string f(); return "Af"; endfunction
  virtual function string v(int k = 0); return $sformatf("Av%0d", k); endfunction
  function str_t td(); return "td"; endfunction
  function int n(); return 77; endfunction
  static function string sf(); return "stat"; endfunction
endclass
class B extends A;
  A in;
  function new(); in = new; endfunction
  virtual function string v(int k = 0); return $sformatf("Bv%0d", k); endfunction
  function void show(); $display(v(1)); $display(super.v(2)); $display(this.f()); $display(in.f()); endfunction
endclass
module top;
  B b; A a; A arr[2]; A q[$];
  initial begin
    b = new; a = b; arr[1] = b; q.push_back(b);
    $display(b.f());
    $display(a.v(3));
    $display(b.in.f());
    $display(arr[1].f());
    $display(q[0].v(4));
    $display(b.td());
    $display(b.f);
    $display(A::sf());
    $display(b.sf());
    b.show();
    $display(1, b.f(), 2);
    $display(b.n());
    $display(b.f().toupper());
    $display(b.f().len());
  end
endmodule
"#,
    );
    assert_eq!(
        msgs,
        [
            "Af", "Bv3", "Af", "Af", "Bv4", "td", "Af", "stat", "stat", "Bv1", "Av2", "Af", "Af",
            "          1Af          2", "         77", "AF", "          2",
        ]
    );
}
