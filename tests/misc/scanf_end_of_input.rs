//! IEEE 1800-2023 §21.3.4.3: `$sscanf` returns EOF (-1) when the string ends
//! before the first conversion or mismatch.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// EOF, 0 for a mismatch, and the count of the assignments.
#[test]
fn empty_and_exhausted_strings() {
    let got = lines(
        r#"
module top;
  int a = 7, b, r; string s;
  initial begin
    r = $sscanf("", "%d", a); $display("T|%0d %0d", r, a);
    r = $sscanf("   ", "%d", a); $display("T|%0d", r);
    r = $sscanf("ab", "abc %d", a); $display("T|%0d", r);
    r = $sscanf("g", "%d", a); $display("T|%0d", r);
    r = $sscanf("5", "%d %d", a, b); $display("T|%0d %0d", r, a);
    r = $sscanf("5 6", "%d %d", a, b); $display("T|%0d %0d", r, b);
    r = $sscanf("", "%s", s); $display("T|%0d", r);
  end
endmodule
"#,
    );
    assert_eq!(got, ["-1 7", "-1", "-1", "0", "1 5", "2 6", "-1",]);
}
