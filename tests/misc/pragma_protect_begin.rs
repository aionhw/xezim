//! IEEE 1800-2023 §34.2, §34.3.1, §34.5.1–§34.5.4 plaintext protect envelopes.

use std::{fs, process::Command};

fn check_cli(name: &str, src: &str, expected: &[&str]) {
    let path = std::env::temp_dir().join(format!("protect_{name}_{}.sv", std::process::id()));
    fs::write(&path, src).expect("write source");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(&path)
        .output();
    fs::remove_file(&path).expect("remove source");
    let out = out.expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && stderr.is_empty(),
        "{stdout}{stderr}"
    );
    let markers: Vec<_> = stdout
        .lines()
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(markers, expected, "{stdout}");
}

#[test]
fn bare_envelope_preserves_macros_declarations_and_line_numbers() {
    // §6.20.4 localparam, §22.5.1 text macros, §22.13 `__LINE__.
    let src = r#"module top;
`pragma protect begin
`define PAYLOAD 42
localparam int A = `PAYLOAD;
localparam int INSIDE_LINE = `__LINE__;
`pragma protect end
initial $display("T|%0d|%0d|%0d|%0d", A, `PAYLOAD, INSIDE_LINE, `__LINE__);
endmodule
"#;
    check_cli("bare", src, &["T|42|42|5|7"]);
}

#[test]
fn bare_begin_with_compound_end_preserves_plaintext() {
    // §22.11 comma-separated expressions and §34.5.31 reset.
    let src = r#"module top;
`pragma protect begin
initial $display("T|inside");
`pragma protect end, reset
endmodule
"#;
    check_cli("mixed", src, &["T|inside"]);
}

#[test]
fn plaintext_surrounding_an_encrypted_envelope_runs() {
    // §34.5.1.2 allows a pre-encrypted envelope within an encryption envelope.
    let src = r#"module top;
initial begin
`pragma protect begin
$display("T|before|%0d", `__LINE__);
`pragma protect begin_protected
`pragma protect encoding = (enctype = "base64", bytes = 9)
`pragma protect data_block
aW5jb3JyZWN0
`pragma protect end_protected
$display("T|after|%0d", `__LINE__);
`pragma protect end
end
endmodule
"#;
    check_cli("nested", src, &["T|before|4", "T|after|10"]);
}
