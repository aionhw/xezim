//! Sibling class value parameter fixes (§5.7.1, §6.20.2, §8.25, §11.6.1):
//! - #1798: negative literal actuals keep their sign through static methods,
//!   class scope, typedefs, and `$cast`
//! - #1799: constant expressions in `extends` clauses bind base value params
//! - #1800: system calls (`$clog2`), casts (`int'(5)`), signed based literals
//!   (`8'shFB`), based literals in `extends` (`'h10`), and operator context
//!   width on typed vs untyped value parameters

#[test]
fn class_value_param_sign_extends_and_expr_actuals_1798_to_1800() {
    let sv = r#"
class ci #(int N = 0);
  static function int g(); return N; endfunction
  function int inst_g(); return N; endfunction
endclass

class cb #(byte B = 0);
  static function int g(); return B; endfunction
endclass

class cu #(parameter P = 0);
  static function int g(); return P; endfunction
  static function int is_neg(); return (P - 10 < 0); endfunction
  function int inst_g(); return P; endfunction
endclass

class ctwo #(int A = 0, int B = 0);
  static function int g(); return A * 10 + B; endfunction
endclass

class d_neg extends ci#(-5); endclass
class d_add extends ci#(2 + 3); endclass
class d_negadd extends ci#(-(2 + 3)); endclass
class d_named extends ci#(.N(-5)); endclass
class d_two extends ctwo#(-3, 4); endclass
class d_hex extends ci#('h10); endclass

module top;
  typedef ci#(-5) ci_neg5_t;
  int fails;
  initial begin
    ci#(-5) h_neg5;
    ci#(5) h_pos5;
    ci#(5) h_dst;
    ci#(-5) h_neg_dst;
    ci#(-8'd5) h_neg_u8;
    cu#(-8'd5) h_untyped_u8;
    int ok1, ok2;
    fails = 0;

    // #1798: negative literal actuals + untyped positive signedness + $cast
    if (ci#(-5)::N != -5) begin $display("FAIL 1798_scope %0d", ci#(-5)::N); fails++; end
    if (ci#(-5)::g() != -5) begin $display("FAIL 1798_static %0d", ci#(-5)::g()); fails++; end
    if (ci_neg5_t::g() != -5) begin $display("FAIL 1798_typedef %0d", ci_neg5_t::g()); fails++; end
    if (cb#(-2)::g() != -2) begin $display("FAIL 1798_byte %0d", cb#(-2)::g()); fails++; end
    if (cu#(5)::is_neg() != 1) begin $display("FAIL 1798_untyped_pos"); fails++; end

    h_neg5 = new;
    h_pos5 = new;
    ok1 = $cast(h_dst, h_neg5);
    ok2 = $cast(h_neg_dst, h_neg5);
    if (ok1 != 0 || ok2 != 1) begin $display("FAIL 1798_cast %0d %0d", ok1, ok2); fails++; end

    // #1799: constant expressions in extends clause
    if (d_neg::g() != -5) begin $display("FAIL 1799_neg %0d", d_neg::g()); fails++; end
    if (d_add::g() != 5) begin $display("FAIL 1799_add %0d", d_add::g()); fails++; end
    if (d_negadd::g() != -5) begin $display("FAIL 1799_negadd %0d", d_negadd::g()); fails++; end
    if (d_named::g() != -5) begin $display("FAIL 1799_named %0d", d_named::g()); fails++; end
    if (d_two::g() != -26) begin $display("FAIL 1799_two %0d", d_two::g()); fails++; end

    // #1800: $clog2, cast, signed based literal, hex in extends, typed vs untyped -8'd5
    if (ci#($clog2(8))::g() != 3) begin $display("FAIL 1800_clog2 %0d", ci#($clog2(8))::g()); fails++; end
    if (ci#(int'(5))::g() != 5) begin $display("FAIL 1800_cast %0d", ci#(int'(5))::g()); fails++; end
    if (ci#(8'shFB)::g() != -5) begin $display("FAIL 1800_shfb %0d", ci#(8'shFB)::g()); fails++; end
    if (d_hex::g() != 16) begin $display("FAIL 1800_hex %0d", d_hex::g()); fails++; end

    h_neg_u8 = new;
    h_untyped_u8 = new;
    if (h_neg_u8.inst_g() != -5) begin $display("FAIL 1800_typed_u8 %0d", h_neg_u8.inst_g()); fails++; end
    if (h_untyped_u8.inst_g() != 251) begin $display("FAIL 1800_untyped_u8 %0d", h_untyped_u8.inst_g()); fails++; end
    if (cu#(-8'd5)::g() != 251) begin $display("FAIL 1800_untyped_scope %0d", cu#(-8'd5)::g()); fails++; end

    $display("FAILS=%0d", fails);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(sv, 1000).unwrap();
    let out: String = sim.output.iter().map(|o| o.message.as_str()).collect::<Vec<_>>().join("\n");
    assert!(out.contains("FAILS=0"), "output:\n{out}");
}
