//! §21.3.3: the `$swrite`/`$sformat` target may be an unpacked array
//! of byte; characters are written left-bound to right-bound,
//! left-justified (§5.9). The array kept its old contents.

use xezim::simulate;

#[test]
fn swrite_into_unpacked_byte_array() {
    let src = r#"
module t;
  byte b[0:4];
  byte c[4:0];
  byte rows[0:1][5:2];
  string str;
  initial begin
    foreach (b[i]) b[i] = 8'h2e;
    $swrite(b, "hi");
    $display("b=%c%c%c%c%c", b[0], b[1], b[2], b[3], b[4]);
    $sformat(c, "abcdefg");
    $display("c=%c%c%c%c%c", c[4], c[3], c[2], c[1], c[0]);
    foreach (rows[i,j]) rows[i][j] = 46;
    $swrite(rows[1], "hi");
    $display("row %0d %0d %0d %0d %0d", rows[0][5], rows[1][5],
             rows[1][4], rows[1][3], rows[1][2]);
    $swrite(str, "xy%0d", 7);
    $display("str=%s", str);
  end
endmodule
"#;
    let sim = simulate(src, 100_000).expect("simulate failed");
    let out = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect::<Vec<_>>()
        .join("\n");
    // Left-justified, tail zero-filled: "hi" then NUL bytes print empty.
    assert!(out.contains("b=hi"), "byte array written: {out:?}");
    assert!(!out.contains("b=....."), "old contents replaced: {out:?}");
    // Descending bounds: left bound first, excess truncated.
    assert!(out.contains("c=abcde"), "descending byte array: {out:?}");
    assert!(out.contains("row 46 104 105 0 0"), "{out:?}");
    assert!(out.contains("str=xy7"), "string target unchanged: {out:?}");
}
