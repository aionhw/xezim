use xezim::simulate;

/// IEEE 1800-2023 §19.5.1.2 (#3016).
#[test]
fn locator_bin_set() {
    let result = simulate(
        r#"
module top;
  int q[$] = {0, 1, 2, 2}, v = 2;
  covergroup cg;
    plain: coverpoint v { bins b[] = q; }
    unique_q: coverpoint v { bins b[] = q.unique; }
  endgroup
  cg c = new;
  initial begin
    c.sample();
    $display("q: %0.2f, q.unique: %0.2f", c.plain.get_coverage(), c.unique_q.get_coverage());
  end
endmodule
"#,
        2000,
    )
    .expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(lines, ["q: 33.33, q.unique: 33.33"]);
}
