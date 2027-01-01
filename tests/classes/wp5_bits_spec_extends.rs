//! WP-5 regression tests:
//! - #3163 / #2841: `$bits()` of a parameterized-class specialization typedef
//!   (`box#(byte)::t`) in constant-eval and runtime; `$bits(pk::s7_t)` folded
//!   as a value arg in a `typedef` specialization.
//! - #3197 / #3198 / #3196: class-param formal width preserved across a
//!   suspending task; child-module constants sizing class-method output/return
//!   types; class-type-parameter argument coerced to the specialization width.
//! - R-C6: `extends Base#(8)(H)` forwards `H` to the base constructor;
//!   `Matrix#(real)` static-local storage keeps its real values after ctor.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100_000)
        .unwrap_or_else(|e| panic!("simulate failed: {e}"))
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

#[test]
fn bits_of_specialized_class_typedef_3163_2841() {
    let out = lines(
        r#"
package pk;
  typedef logic [6:0] s7_t;
endpackage
module t;
  class box #(type T = int);
    typedef T t;
  endclass
  class two #(type A = int, type B = byte, int N = 1);
    static function int n_val(); return N; endfunction
  endclass
  localparam int BYTE = $bits(box#(byte)::t);
  localparam int VEC  = $bits(box#(logic [2:0])::t);
  typedef two #(int, byte, $bits(pk::s7_t)) bits_t;
  initial begin
    $display("T|%0d,%0d %0d,%0d %0d", BYTE, VEC,
             $bits(box#(byte)::t), $bits(box#(logic [2:0])::t), bits_t::n_val());
  end
endmodule
"#,
    );
    assert!(
        out.iter().any(|m| m.contains("T|8,3 8,3 7")),
        "specialized-class $bits wrong: {out:?} (expect T|8,3 8,3 7)"
    );
}

#[test]
fn class_param_and_child_formal_widths_3197_3198_3196() {
    let out = lines(
        r#"
module child;
  localparam W = 32;
  class c;
    task out(output logic [W-1:0] a); a = 32'hdeadb107; endtask
    function logic [W-1:0] result(); return 32'hdeadb107; endfunction
  endclass
  c o = new; logic [31:0] w;
  initial begin
    o.out(w);
    $display("T|%h %h", w, o.result());
  end
endmodule
module below;
  typedef logic [15:0] m16_t;
  typedef logic [7:0]  m8_t;
  class alu #(type TD = logic, type T2 = logic);
    function TD zero_extend(T2 a); return $unsigned(a); endfunction
  endclass
  alu #(m16_t, m8_t) a = new;
  initial $display("T|zext %h", a.zero_extend(16'h80ce));
endmodule
module t;
  class driver #(int W = 32);
    logic [31:0] seen;
    task send_delay(input logic [W-1:0] a); seen = a; #1; endtask
  endclass
  driver #(32) d = new;
  child u1();
  below u2();
  initial begin
    d.send_delay(32'h80001235);
    $display("T|tsk %h", d.seen);
  end
endmodule
"#,
    );
    assert!(
        out.iter().any(|m| m.contains("T|deadb107 deadb107")),
        "child-module class formal widths wrong: {out:?} (expect T|deadb107 deadb107)"
    );
    assert!(
        out.iter().any(|m| m.contains("T|zext 00ce")),
        "class-type-param arg coercion wrong: {out:?} (expect zext 00ce)"
    );
    assert!(
        out.iter().any(|m| m.contains("T|tsk 80001235")),
        "class-param formal width lost across #1: {out:?} (expect tsk 80001235)"
    );
}

#[test]
fn super_ctor_arg_forward_and_real_static_local_rc6() {
    let out = lines(
        r#"
module t;
  virtual class base_c #(int W = 4);
    int w;
    function new(int w0 = W); w = w0; endfunction
  endclass
  class leaf_c #(int H = 3) extends base_c #(8) (H);
    function int area(); return w * H; endfunction
  endclass
  class Matrix #(type T = int, int R = 2, int C = 2);
    T data[R][C];
    function new(); foreach (data[i, j]) data[i][j] = T'(0); endfunction
    function void set(int r, int c, T v); data[r][c] = v; endfunction
    function T get(int r, int c); return data[r][c]; endfunction
  endclass
  leaf_c lc = new;
  initial begin
    static Matrix #(real, 2, 4) mr = new;
    mr.set(0, 0, 1.5);
    $display("T|%0d %0f", lc.area(), mr.get(0, 0));
  end
endmodule
"#,
    );
    assert!(
        out.iter().any(|m| m.contains("T|9 1.500000")),
        "super-ctor arg forward / real static-local wrong: {out:?} (expect T|9 1.500000)"
    );
}