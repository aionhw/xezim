//! IEEE 1800-2023 §5.9, §22.5.1: a string literal in a macro argument ends at
//! its closing quote, also after an escaped backslash.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// One, two and an escaped quote after a backslash, before and after another
/// argument.
#[test]
fn escaped_backslashes() {
    let got = lines(
        r#"
`define P(x, y) $display("T|%s|%s", x, y);
`define Q(x) `P(x, "e")
module top;
  initial begin
    `P("a\\", "b")
    `P("c", "d\\")
    `P("\\\"", "(,")
    `P("\\\\", ")")
    `Q("f\\")
    $display("T|%s", "`Q(g\\"); // `P("h\\
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            r#"a\|b"#, r#"c|d\"#, r#"\"|(,"#, r#"\\|)"#, r#"f\|e"#, r#"`Q(g\"#,
        ]
    );
}
