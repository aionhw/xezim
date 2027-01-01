use xezim::simulate;

/// §18.3: "For each active random variable of enum type, the solver shall
/// select a value from the set of named constants defined by the
/// corresponding enum. The solver shall not assign a value to a random
/// variable of enum type that lies outside its associated named constant
/// set". A `std::randomize` target of enum type is such a variable, so an
/// inline constraint naming only a non-member value is infeasible: the
/// call returns 0 and the variable keeps its previous value (§18.6.1).
#[test]
fn std_randomize_enum_target_stays_in_named_domain() {
    let source = r#"
typedef enum {A=0, B=1} e_t;
typedef enum logic [2:0] {P=3'd2, Q=3'd5} f_t;
module top;
  e_t e;
  f_t f;
  int r;
  int err;
  initial begin
    err = 0;
    e = B;
    r = std::randomize(e) with {e == 2;};
    if (r != 0 || e != B) err++;
    r = std::randomize(e) with {e == A;};
    if (r != 1 || e != A) err++;
    f = Q;
    r = std::randomize(f) with {f == 3;};
    if (r != 0 || f != Q) err++;
    r = std::randomize(f) with {f inside {[0:7]};};
    if (r != 1 || (f != P && f != Q)) err++;
    repeat (50) begin
      r = std::randomize(e);
      if (r != 1 || (e != A && e != B)) err++;
    end
    if (err == 0) $display("PASS");
    else $fatal(1, "FAIL err=%0d", err);
    $finish;
  end
endmodule
"#;
    let result = simulate(source, 100).unwrap();
    let output = result
        .output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(output.contains("PASS"), "{output}");
}
