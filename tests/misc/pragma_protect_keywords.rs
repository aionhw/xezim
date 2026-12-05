//! IEEE 1800-2023 §34.2, §34.3, §34.5.3, §34.5.4: a decryption envelope opens
//! and closes at `begin_protected` and `end_protected` written after other
//! pragma expressions of the same `protect` pragma; plaintext `begin`/`end`
//! regions around it are kept.

#[test]
fn comma_separated_protect_keywords_delimit_the_encrypted_payload() {
    let src = r#"module top;
`pragma protect data_method = "aes128-cbc", begin
initial $display("T|before|%0d", `__LINE__);
`pragma protect encoding = (enctype = "base64", bytes = 9), begin_protected
`pragma protect data_block
aW5jb3JyZWN0 !!! not source text
`pragma protect end_protected, reset
initial #1 $display("T|after|%0d", `__LINE__);
`pragma protect end
endmodule
"#;
    let sim = xezim::simulate(src, 10).expect("simulate protect envelopes");
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(lines, ["T|before|3", "T|after|8"]);
}
