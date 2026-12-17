//! IEEE 1800-2023 Annex D: `$sreadmemb`/`$sreadmemh(mem, start, finish,
//! string {, string})` load a memory from strings, in the format of a
//! `$readmem` file (whitespace-separated values, `@address`). The task was
//! accepted and ignored: "memory left unchanged". Tracks
//! #1927.

use xezim::simulate;

fn output(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("T|"))
        .collect()
}

fn run(body: &str) -> Vec<String> {
    output(&format!(
        "module t;\n  reg [7:0] m [0:3];\n  reg [3:0] b [0:1];\n  initial begin\n{body}\n    $finish;\n  end\nendmodule\n"
    ))
}

#[test]
fn hex_strings_fill_the_memory_in_order() {
    let out = run(r#"
    $sreadmemh(m, 0, 3, "0A 0B", "0C 0D");
    $display("T|%h %h %h %h", m[0], m[1], m[2], m[3]);"#);
    assert_eq!(out, ["T|0a 0b 0c 0d"], "{out:?}");
}

#[test]
fn binary_strings() {
    let out = run(r#"
    $sreadmemb(b, 0, 1, "1010 0101");
    $display("T|%b %b", b[0], b[1]);"#);
    assert_eq!(out, ["T|1010 0101"], "{out:?}");
}

#[test]
fn loading_stops_at_the_finish_address() {
    let out = run(r#"
    $sreadmemh(m, 1, 2, "AA BB CC");
    $display("T|%h %h %h %h", m[0], m[1], m[2], m[3]);"#);
    assert_eq!(out, ["T|xx aa bb xx"], "{out:?}");
}

#[test]
fn address_marker_in_a_string() {
    let out = run(r#"
    $sreadmemh(m, 0, 3, "@2 11 22");
    $display("T|%h %h %h %h", m[0], m[1], m[2], m[3]);"#);
    assert_eq!(out, ["T|xx xx 11 22"], "{out:?}");
}

/// Annex D: string input uses the same linear addresses as file input.
#[test]
fn loads_multidimensional_memory() {
    let src = r#"module t;
  reg [7:0] m [0:1][0:1];
  initial begin
    $sreadmemh(m, 0, 3, "0A", "@2 0C 0D");
    $display("T|%h %h %h %h", m[0][0], m[0][1], m[1][0], m[1][1]);
    $finish;
  end
endmodule"#;
    assert_eq!(output(src), ["T|0a xx 0c 0d"]);
}
