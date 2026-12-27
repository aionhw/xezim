//! IEEE 1800-2023 §8.23: the name before `::` is a class, not a variable of
//! that name or a null object. The values are the reference simulator's.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// §8.25: a static method named like a built-in one runs in the
/// specialization of a package's class that the call names.
#[test]
fn static_methods_named_like_built_in_ones() {
    let got = lines(
        r#"
package pk;
  class C #(type T = logic [11:0]);
    static function int min(int a); return $bits(T) + a; endfunction
    static function int size(int a); return $bits(T) + a; endfunction
    static function int sum(int a); return $bits(T) + a; endfunction
    static function int other(int a); return $bits(T) + a; endfunction
    static function int nested(int a); return pk::C#(T)::min(a) + min(a); endfunction
  endclass
endpackage
module top;
  int s;
  initial begin
    $display("T|%0d %0d", pk::C#(logic [15:0])::min(100), pk::C#()::min(100));
    $display("T|%0d %0d", pk::C#(logic [15:0])::size(100), pk::C#()::size(100));
    $display("T|%0d %0d", pk::C#(logic [15:0])::sum(100), pk::C#()::sum(100));
    $display("T|%0d %0d", pk::C#(logic [15:0])::other(100), pk::C#()::other(100));
    $display("T|%0d", pk::C#(logic [8:0])::nested(100));
    s = pk::C#(logic [15:0])::min(100) + pk::C#(logic [3:0])::min(200);
    $display("T|%0d", s);
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        ["116 112", "116 112", "116 112", "116 112", "218", "320"]
    );
}

/// §23.9: `cfg::p` is the static property of the class `cfg`, and `cfg.p` that
/// of the variable `cfg`, an object of another class.
#[test]
fn a_variable_named_like_the_class() {
    let got = lines(
        r#"
class item;
  int id;
  item next;
  function new(int i = 0); id = i; endfunction
endclass
class cfg;
  static item i;
  static int n = 10;
  static function int own(); return i.id; endfunction
endclass
class other;
  static item i;
  static int n = 20;
  static function int own(); return i.id; endfunction
endclass
class user;
  other cfg = new;
  function void go();
    $display("T|%0d %0d, %0d %0d, %0d %0d", cfg::i.id, cfg.i.id, cfg::i.next.id, cfg.i.next.id,
        cfg::n, cfg.n);
    cfg::i.id = 7;
    cfg.i.id = 8;
    $display("T|%0d %0d, %0d %0d", cfg::i.id, cfg.i.id, cfg::own(), other::own());
  endfunction
endclass
module top;
  other cfg = new;
  user u = new;
  initial #1 begin
    cfg::i = new(1);
    cfg.i = new(2);
    cfg::i.next = new(3);
    cfg.i.next = new(4);
    $display("T|%0d %0d, %0d %0d", cfg::i.id, cfg.i.id, cfg::i.next.id, cfg.i.next.id);
    cfg::i.id = 5;
    cfg.i.id = 6;
    $display("T|%0d %0d, %0d %0d", cfg::i.id, cfg.i.id, cfg::own(), other::own());
    cfg::n = 11;
    cfg.n = 21;
    $display("T|%0d %0d, %0d", cfg::n, cfg.n, other::n);
    u.go();
  end
endmodule
"#,
    );
    let expected = [
        "1 2, 3 4",
        "5 6, 5 6",
        "11 21, 21",
        "5 6, 3 4, 11 21",
        "7 8, 7 8",
    ];
    assert_eq!(got, expected);
}
