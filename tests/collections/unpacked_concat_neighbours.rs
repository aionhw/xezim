//! §10.10: unpacked-array concatenation preserves row values and evaluates
//! each operand once before replacing the target.

fn check(source: &str) {
    let sim = xezim::simulate(source, 20).expect("simulate");
    assert!(sim.output.iter().any(|line| line.message.trim() == "PASS"));
}

#[test]
fn array_concatenation_takes_fixed_rows_whole() {
    check(
        r#"
module top;
  typedef int row_t[2];
  localparam row_t R = '{5, 6};
  row_t q[$] = {R, R};
  row_t da[];
  row_t row = '{7, 8};
  class C;
    static row_t st[$] = {R, R};
    row_t prop[$] = {R, R};
  endclass
  initial begin
    C c = new;
    if (q.size() != 2 || q[0][0] != 5 || q[1][1] != 6)
      $fatal(1, "module queue initializer");
    if (C::st.size() != 2 || C::st[0][0] != 5 || C::st[1][1] != 6)
      $fatal(1, "static queue initializer");
    if (c.prop.size() != 2 || c.prop[0][0] != 5 || c.prop[1][1] != 6)
      $fatal(1, "instance queue initializer");
    q = {q, row};
    if (q.size() != 3 || q[1][0] != 5 || q[2][0] != 7 || q[2][1] != 8)
      $fatal(1, "queue concat alias");
    da = {row, R};
    if (da.size() != 2 || da[0][0] != 7 || da[1][1] != 6)
      $fatal(1, "dynamic array assignment");
    $display("PASS");
  end
endmodule
"#,
    );
}

#[test]
fn array_concat_probes_do_not_repeat_associative_indices_or_receivers() {
    check(
        r#"
module top;
  class Box; int q[$]; endclass
  Box b;
  byte m[int];
  byte bs[$];
  int qs[$];
  int calls, index;
  function automatic Box get();
    calls++;
    return b;
  endfunction
  initial begin
    b = new;
    b.q = {7, 8};
    m[0] = 'h11;
    m[1] = 'h22;
    bs = {m[index++], 8'h55};
    if (index != 1 || bs.size() != 2 || bs[0] != 'h11)
      $fatal(1, "associative index ran twice");
    qs = {get().q, 9};
    if (calls != 1 || qs.size() != 3 || qs[0] != 7 || qs[1] != 8)
      $fatal(1, "queue receiver ran twice");
    $display("PASS");
  end
endmodule
"#,
    );
}

#[test]
fn nested_packed_concat_diagnoses_an_unpacked_operand() {
    let temp = std::process::Command::new("mktemp")
        .arg("-d")
        .arg(std::env::temp_dir().join("xezim-nested-concat.XXXXXX"))
        .output()
        .unwrap();
    assert!(temp.status.success(), "{temp:?}");
    let dir = std::path::PathBuf::from(String::from_utf8(temp.stdout).unwrap().trim_end());
    let source = dir.join("top.sv");
    std::fs::write(
        &source,
        r#"
module top;
  byte src[$] = {8'h12, 8'h34};
  int dst[$];
  initial begin
    dst = {0, {4'h1, 4'h2}};
    if (dst.size() != 2 || dst[1] != 'h12) $fatal(1, "packed concat");
    dst = {0, {src, 4'h3}};
    $finish;
  end
endmodule
"#,
    )
    .unwrap();
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--no-cache")
        .arg(&source)
        .current_dir(&dir)
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{stderr}");
    assert!(
        stderr.contains("unpacked operand in a nested concatenation"),
        "{stderr}"
    );
}
