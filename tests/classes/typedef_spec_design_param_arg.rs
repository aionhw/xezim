//! IEEE 1800-2017 §8.25, §23.10: a value argument of a class specialization
//! is the value of its expression in the scope that writes it. A typedef in
//! a module whose argument names the module's parameters, `typedef B #(M*8)
//! t;` or `typedef C #(DATA_W) t;` with a class parameter also called
//! `DATA_W`, gave the class its default: the expression was dropped because
//! it is not a package constant, and the bare name was read back inside the
//! class as the class's own parameter.

#[test]
fn typedef_specialization_folds_module_parameter_arguments() {
    let src = r#"
class B #(parameter int N = 8);
  static function void show(string s); $display("T|%s N=%0d", s, N); endfunction
endclass
class C #(int DATA_W = 8);
  function void show(string s); $display("T|%s DATA_W=%0d", s, DATA_W); endfunction
endclass
class D #(int K = 8);
  function void show(string s);
    logic [K-1:0] x;
    $display("T|%s K=%0d bits=%0d", s, K, $bits(x));
  endfunction
endclass
module t;
  parameter int DATA_W = 32;
  localparam int unsigned M = 2;
  typedef B #(.N(M*8)) b_named_t;
  typedef B #(M*8) b_pos_t;
  typedef B #($clog2(M*8) + 1) b_clog_t;
  typedef B #((M > 1) ? 3 : 4) b_cond_t;
  typedef C #(DATA_W) c_same_t;
  typedef D #(DATA_W + 1) d_expr_t;
  c_same_t a;
  d_expr_t b;
  initial begin
    b_named_t::show("named");
    b_pos_t::show("pos");
    b_clog_t::show("clog");
    b_cond_t::show("cond");
    a = new;
    b = new;
    a.show("same");
    b.show("expr");
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate typedef specializations");
    let got: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(
        got,
        [
            "T|named N=16",
            "T|pos N=16",
            "T|clog N=5",
            "T|cond N=3",
            "T|same DATA_W=32",
            "T|expr K=33 bits=33",
        ]
    );
}
