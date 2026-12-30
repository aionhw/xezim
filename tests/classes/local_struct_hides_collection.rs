//! §23.9: a struct that a method declares hides a collection of its class with
//! the same name, also when another class or the module has a collection of that
//! name. Reference, Verilator 5.046: the same lines.

use super::check_output::check;

#[test]
fn static_collections_that_two_classes_declare() {
    check(
        r#"
typedef struct {int a; int b;} st_t;
`define BODY \
  static int q [$]; \
  static int d []; \
  static int m [string]; \
  static function int queue(); st_t q; q.a = 3; q.b = 4; return 10 * q.a + q.b; endfunction \
  static function int dyn(); st_t d; d.a = 3; d.b = 4; return 10 * d.a + d.b; endfunction \
  static function int assoc(); st_t m; m.a = 3; m.b = 4; return 10 * m.a + m.b; endfunction \
  static function int pattern(); st_t q; q = '{5, 6}; return 10 * q.a + q.b; endfunction \
  static function int rows(); st_t q [2]; q[1].a = 3; q[1].b = 4; return 10 * q[1].a + q[1].b; endfunction \
  static function int formal(st_t q); q.a = q.a + 1; return 10 * q.a + q.b; endfunction \
  static function int scalar(); int q; q = 34; return q; endfunction \
  static function int after(); begin st_t q; q.a = 1; end q.push_back(7); return q.size(); endfunction
class One;
  `BODY
endclass
class Two #(int W = 8);
  `BODY
endclass
`define RUN(C) \
  $display("%0d %0d %0d %0d %0d %0d %0d", C::queue(), C::dyn(), C::assoc(), C::pattern(), C::rows(), C::formal(v), C::scalar()); \
  n = C::after(); \
  $display("after %0d, sizes %0d %0d %0d", n, C::q.size(), C::d.size(), C::m.num());
module top;
  st_t v;
  int n;
  initial begin
    v.a = 2; v.b = 4;
    `RUN(One)
    `RUN(Two#(5))
    $finish;
  end
endmodule
"#,
        &[
            "34 34 34 56 34 34 34",
            "after 1, sizes 1 0 0",
            "34 34 34 56 34 34 34",
            "after 1, sizes 1 0 0",
        ],
    );
}

#[test]
fn a_collection_of_the_object_and_one_of_the_module() {
    check(
        r#"
typedef struct {int a; int b;} st_t;
class C;
  int q [$];
  function int local_struct(); st_t q; q.a = 3; q.b = 4; return 10 * q.a + q.b; endfunction
  function int formal(st_t q); q.a = q.a + 1; return 10 * q.a + q.b; endfunction
  function int after(); begin st_t q; q.a = 1; end q.push_back(7); return q.size(); endfunction
endclass
module top;
  int q [$];
  C c = new;
  st_t v;
  int n;
  initial begin
    v.a = 2; v.b = 4;
    $display("%0d %0d", c.local_struct(), c.formal(v));
    n = c.after();
    $display("after %0d, sizes %0d %0d", n, c.q.size(), q.size());
    $finish;
  end
endmodule
"#,
        &["34 34", "after 1, sizes 1 0"],
    );
}
