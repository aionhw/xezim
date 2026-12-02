//! IEEE 1800-2023 §5.9 and §5.9.1: string continuations and escape parity.

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_TMP: AtomicUsize = AtomicUsize::new(0);

fn check(source: &str, flags: &[&str], expected: &str) {
    for (ending, source) in [
        ("LF", source.to_owned()),
        ("CRLF", source.replace('\n', "\r\n")),
    ] {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "xezim-string-{}-{stamp}-{seq}.sv",
            std::process::id()
        ));
        std::fs::write(&path, source).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["--no-cache", "--verbose"])
            .args(flags)
            .arg(&path)
            .output();
        std::fs::remove_file(path).unwrap();
        let out = result.unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{ending}: {stdout}\n{stderr}");
        assert!(
            !stderr.contains("unknown escape sequence"),
            "{ending}: {stderr}"
        );
        assert!(stdout.contains(expected), "{ending}: {stdout}");
    }
}

/// §5.9 Examples 1–2, §6.16.1 and §21.2.1. Quoted continuation also
/// applies in IEEE 1800-2017 mode.
#[test]
fn quoted_examples_and_escape_controls() {
    const SOURCE: &str = r#"
module top;
  string s;
  initial begin
    $display("T|1|Humpty Dumpty sat on a wall. \
Humpty Dumpty had a great fall.");
    $display("T|2|Humpty Dumpty sat on a wall.\n\
Humpty Dumpty had a great fall.");
    s = "a\
  b"; $display("T|space|[%s] %0d", s, s.len());
    s = "\
"; $display("T|empty|%0d", s.len());
    s = "\\\
"; $display("T|odd|[%s] %0d", s, s.len());
    $display("T|escapes|[%s]", "\"\x41\101\\n");
    $finish;
  end
endmodule
"#;
    let expected = concat!(
        "T|1|Humpty Dumpty sat on a wall. Humpty Dumpty had a great fall.\n",
        "T|2|Humpty Dumpty sat on a wall.\nHumpty Dumpty had a great fall.\n",
        "T|space|[a  b] 4\nT|empty|0\nT|odd|[\\] 1\nT|escapes|[\"AA\\n]\n",
    );
    check(SOURCE, &[], expected);
    check(SOURCE, &["--sv2017"], expected);
}

/// §5.9 Examples 3–4 and §6.16.1/§6.16.3. An escaped backslash leaves the
/// following raw newline in a triple-quoted literal.
#[test]
fn triple_quoted_examples_and_escape_parity() {
    const SOURCE: &str = r#"
module top;
  string s;
  initial begin
    $display("""T|3|Humpty Dumpty sat on a "wall".
Humpty Dumpty had a great fall. """);
    $display("""T|4|Humpty Dumpty sat on a wall. \
Humpty Dumpty had a great fall. """);
    s = """a\
  b"""; $display("T|space|[%s] %0d", s, s.len());
    s = """\
"""; $display("T|empty|%0d", s.len());
    s = """\n\
"""; $display("T|newline|%0d %02h", s.len(), s.getc(0));
    s = """\\\
"""; $display("T|odd|%0d %02h", s.len(), s.getc(0));
    s = """\\
"""; $display("T|even|%0d %02h %02h", s.len(), s.getc(0), s.getc(1));
    $finish;
  end
endmodule
"#;
    check(
        SOURCE,
        &[],
        concat!(
            "T|3|Humpty Dumpty sat on a \"wall\".\nHumpty Dumpty had a great fall. \n",
            "T|4|Humpty Dumpty sat on a wall. Humpty Dumpty had a great fall. \n",
            "T|space|[a  b] 4\nT|empty|0\nT|newline|1 0a\nT|odd|1 5c\nT|even|2 5c 0a\n",
        ),
    );
}

/// §5.9, §6.20.2, §8.3, §9.2.2.2, §10.3, §13.5.1, §20.6.2, §22.5.1
/// and §26.3. Both elaboration and runtime consume the decoded string.
#[test]
fn continuations_in_constant_and_runtime_contexts() {
    const SOURCE: &str = r#"
`define ID(arg) arg
package pkg;
  parameter P = "a\
b";
endpackage
module top #(parameter P = """a\
b""");
  localparam L = "a\
b";
  class Box;
    string value = "a\
b";
  endclass
  Box obj;
  logic select_value;
  wire [15:0] continuous_value;
  logic [15:0] packed_value, comb;
  assign continuous_value = "a\
b";
  always_comb comb = select_value ? """a\
b""" : 16'h0000;
  function automatic logic [15:0] pass(input logic [15:0] arg);
    return arg;
  endfunction
  initial begin
    obj = new;
    packed_value = "a\
b";
    select_value = 1;
    #1;
    $display("T|width|%0d %0d %0d", $bits(L), $bits(P), $bits(pkg::P));
    $display("T|const|%h %h %h", L, P, pkg::P);
    $display("T|packed|%h %h %h", packed_value, continuous_value, comb);
    $display("T|arg|%h [%s]", pass("a\
b"), obj.value);
    $display("T|macro|[%s]", `ID("a\
b"));
    $finish;
  end
endmodule
"#;
    check(
        SOURCE,
        &[],
        concat!(
            "T|width|16 16 16\nT|const|6162 6162 6162\n",
            "T|packed|6162 6162 6162\nT|arg|6162 [ab]\nT|macro|[ab]\n",
        ),
    );
}
