//! Non-ASCII source text (§5.2, §5.3): a no-break space pasted from a
//! document is read as white space and a leading byte-order mark as an
//! encoding signature, so both files run; stray non-ASCII in code (smart
//! quotes) is a clean parse error at that character — never a panic in
//! diagnostic rendering (which a mid-character span used to cause).

use std::path::PathBuf;
use std::process::Command;

fn run(name: &str, source: &str) -> (i32, String, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("non_ascii_source")
        .join(name);
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("top.sv"), source).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "top.sv"])
        .output()
        .expect("run xezim");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn no_break_space_indentation_runs() {
    let (code, stdout, stderr) = run(
        "nbsp",
        "module m;\n\u{a0} initial begin\n\u{a0}\u{a0} $display(\"hi\");\n\u{a0} end\nendmodule\n",
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("hi"), "stdout: {stdout}");
}

#[test]
fn leading_byte_order_mark_runs() {
    let (code, stdout, stderr) = run(
        "bom",
        "\u{feff}module m; initial $display(\"bom\"); endmodule\n",
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("bom"), "stdout: {stdout}");
}

#[test]
fn smart_quotes_are_a_clean_parse_error() {
    let (code, _stdout, stderr) = run(
        "smart",
        "module m; initial begin int x; x = \u{201c}hi\u{201d}; end endmodule\n",
    );
    assert_eq!(code, 1, "stderr: {stderr}");
    assert!(stderr.contains("error:"), "stderr: {stderr}");
    assert!(!stderr.contains("panicked"), "stderr: {stderr}");
    assert!(!stderr.contains("char boundary"), "stderr: {stderr}");
}

#[test]
fn byte_order_mark_in_included_file_runs() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("non_ascii_source")
        .join("bom_include");
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(
        dir.join("inc.svh"),
        "\u{feff}`define GREETING \"included\"\n",
    )
    .expect("write include");
    std::fs::write(
        dir.join("top.sv"),
        "`include \"inc.svh\"\nmodule m; initial $display(`GREETING); endmodule\n",
    )
    .expect("write top");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "top.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");
    assert!(stdout.contains("included"), "stdout: {stdout}");
}
