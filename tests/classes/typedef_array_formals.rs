//! §6.18, §13.5: a method formal whose type is a typedef of an array or a queue
//! keeps its elements once the method runs as compiled code, which starts after
//! some 30 calls. Every function is called 100 times, and the count of wrong
//! results is printed. Reference, Verilator 5.046: the same lines.

use super::check_output::check;

const DECLARATIONS: &str = r#"
typedef int row_t [3];
typedef row_t alias_t;
typedef int two_t [2][3];
typedef logic [39:0] down_t [2:0];
typedef byte unsigned dyn_t [];
typedef int queue_t [$];
typedef int names_t [string];
typedef int keys_t [int];
package pk;
  typedef int row_t [3];
endpackage
module top;
  int bad;
  row_t r;
  function automatic void report(string name);
    $display("%s %0d wrong", name, bad);
    bad = 0;
  endfunction
"#;

#[test]
fn fixed_arrays() {
    check(
        &(DECLARATIONS.to_string()
            + r#"
  class C;
    typedef int own_t [3];
    static function int named(row_t x); return 100 * x[0] + 10 * x[1] + x[2]; endfunction
    static function int alias_of(alias_t x); return 100 * x[0] + 10 * x[1] + x[2]; endfunction
    static function int two(two_t x); return 100 * x[0][1] + 10 * x[1][0] + x[1][2]; endfunction
    static function int down(down_t x); return 100 * x[0] + 10 * x[1] + x[2]; endfunction
    static function int own(own_t x); return 100 * x[0] + 10 * x[1] + x[2]; endfunction
    static function int scoped(pk::row_t x); return 100 * x[0] + 10 * x[1] + x[2]; endfunction
    static function int middle(int a, row_t x, int b); return a * x[0] + b * x[2]; endfunction
    static function int written_out(int x [3]); return 100 * x[0] + 10 * x[1] + x[2]; endfunction
  endclass
  two_t t;
  down_t d;
  pk::row_t p;
  C::own_t o;
  initial begin
    r = '{1, 2, 3}; t = '{'{0, 1, 0}, '{2, 0, 3}}; p = '{1, 2, 3}; o = '{1, 2, 3};
    d[0] = 1; d[1] = 2; d[2] = 3;
    repeat (100) bad += C::named(r) != 123; report("typedef");
    repeat (100) bad += C::alias_of(r) != 123; report("typedef of a typedef");
    repeat (100) bad += C::two(t) != 123; report("two dimensions");
    repeat (100) bad += C::down(d) != 123; report("descending");
    repeat (100) bad += C::own(o) != 123; report("typedef of the class");
    repeat (100) bad += C::scoped(p) != 123; report("typedef of a package");
    repeat (100) bad += C::middle(2, r, 3) != 11; report("between scalars");
    repeat (100) bad += C::written_out(r) != 123; report("written out");
    $finish;
  end
endmodule
"#),
        &[
            "typedef 0 wrong",
            "typedef of a typedef 0 wrong",
            "two dimensions 0 wrong",
            "descending 0 wrong",
            "typedef of the class 0 wrong",
            "typedef of a package 0 wrong",
            "between scalars 0 wrong",
            "written out 0 wrong",
        ],
    );
}

#[test]
fn queues_dynamic_and_associative_arrays() {
    check(
        &(DECLARATIONS.to_string()
            + r#"
  class C;
    static function int queue(queue_t x); return 10 * x[0] + x[1]; endfunction
    static function int dyn(dyn_t x); return 10 * x[0] + x[1]; endfunction
    static function int names(names_t x); return 10 * x["a"] + x["b"]; endfunction
    static function int keys(keys_t x); return 10 * x[1] + x[2]; endfunction
  endclass
  queue_t q;
  dyn_t d;
  names_t n;
  keys_t k;
  initial begin
    q = '{5, 7}; d = '{5, 7}; n["a"] = 5; n["b"] = 7; k[1] = 5; k[2] = 7;
    repeat (100) bad += C::queue(q) != 57; report("queue");
    repeat (100) bad += C::dyn(d) != 57; report("dynamic array");
    repeat (100) bad += C::names(n) != 57; report("string keys");
    repeat (100) bad += C::keys(k) != 57; report("integer keys");
    $finish;
  end
endmodule
"#),
        &[
            "queue 0 wrong",
            "dynamic array 0 wrong",
            "string keys 0 wrong",
            "integer keys 0 wrong",
        ],
    );
}

#[test]
fn methods_of_objects_and_specializations() {
    check(
        &(DECLARATIONS.to_string()
            + r#"
  class B;
    function int plain(row_t x); return 100 * x[0] + 10 * x[1] + x[2]; endfunction
    virtual function int over(row_t x); return x[0]; endfunction
  endclass
  class D extends B;
    virtual function int over(row_t x); return 100 * x[0] + 10 * x[1] + x[2]; endfunction
  endclass
  class S #(int W = 8);
    typedef int own_t [3];
    static function int own(own_t x); return 100 * x[0] + 10 * x[1] + x[2] + W; endfunction
    static function int from_a_method(row_t x);
      from_a_method = 0;
      for (int i = 0; i < 100; i++) from_a_method += own(x) != 123 + W;
    endfunction
  endclass
  // Its own `own_t` is no array.
  class Outside;
    typedef int own_t;
    static function int run(row_t x);
      run = 0;
      for (int i = 0; i < 100; i++) run += S#(5)::own(x) != 128;
    endfunction
  endclass
  D d = new;
  B b;
  initial begin
    r = '{1, 2, 3}; b = d;
    repeat (100) bad += d.plain(r) != 123; report("method");
    repeat (100) bad += b.over(r) != 123; report("virtual method");
    repeat (100) bad += S#(5)::own(r) != 128; report("specialization");
    bad = S#(6)::from_a_method(r); report("called from a method");
    bad = Outside::run(r); report("called from another class");
    $finish;
  end
endmodule
"#),
        &[
            "method 0 wrong",
            "virtual method 0 wrong",
            "specialization 0 wrong",
            "called from a method 0 wrong",
            "called from another class 0 wrong",
        ],
    );
}
