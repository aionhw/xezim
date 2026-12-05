//! IEEE 1800-2023 §5.9 and §22.5.1: a string literal continued onto the next
//! line is one string literal to the preprocessor, in the source text and in
//! a macro body. Expected values match the reference simulator.

fn check(source: &str, expected: &[&str]) {
    for (ending, source) in [
        ("LF", source.to_owned()),
        ("CRLF", source.replace('\n', "\r\n")),
    ] {
        let sim = xezim::simulate(&source, 100).expect("simulate string continuations");
        let lines: Vec<_> = sim
            .output
            .iter()
            .map(|line| line.message.as_str())
            .filter(|line| line.starts_with("T|"))
            .collect();
        assert_eq!(lines, expected, "{ending}");
    }
}

/// No macro expands in a later line of a continued string, and a comment
/// marker there is text; a macro after the string still expands, and
/// `__LINE__` names the physical line.
#[test]
fn later_lines_of_a_continued_string_are_string_text() {
    check(
        r#"
module top;
  string s;
`define FOO bar
`define ID(a) a
  initial begin
    s = "abc\
`FOO"; $display("T|ln|%0d [%s]", `__LINE__, s);
    $display("T|ln2|%0d", `__LINE__);
    s = {"x\
y", `ID("p\
q")}; $display("T|mix|[%s] %0d", s, `__LINE__);
    s = $sformatf("%s\
%0d", "a\
`FOO", 5); $display("T|sf|[%s]", s);
    s = "abc\
// not a comment"; $display("T|c1|[%s]", s);
    s = "x\
/* blk */y"; $display("T|c4|[%s]", s);
  end
endmodule
"#,
        &[
            "T|ln|8 [abc`FOO]",
            "T|ln2|9",
            "T|mix|[xypq] 12",
            "T|sf|[a`FOO5]",
            "T|c1|[abc// not a comment]",
            "T|c4|[x/* blk */y]",
        ],
    );
}

/// A string literal continued inside a macro body ignores the escaped line
/// end too, with and without formal arguments.
#[test]
fn a_continued_string_in_a_macro_body() {
    check(
        r#"
module top;
  string s;
`define S "ab\
cd"
`define T(x) {x, "y\
z"}
  initial begin
    s = `S; $display("T|m1|[%s] %0d", s, s.len());
    s = `T("p"); $display("T|m2|[%s] %0d", s, s.len());
  end
endmodule
"#,
        &["T|m1|[abcd] 4", "T|m2|[pyz] 3"],
    );
}

/// §22.13: `__LINE__` after a macro's actual arguments that span lines names
/// its own physical line.
#[test]
fn line_after_a_multi_line_macro_call() {
    check(
        r#"`define ID(a) a
module top;
  initial begin
    $display("T|j1|%0d %0d", `ID(
1), `__LINE__);
    $display("T|j2|%0d %0d", `ID(`__LINE__
), `__LINE__);
  end
endmodule
"#,
        &["T|j1|1 5", "T|j2|6 7"],
    );
}
