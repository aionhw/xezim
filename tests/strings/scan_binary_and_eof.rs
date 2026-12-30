//! IEEE 1800-2023 §21.3.4.3: `%u`/`%z` scan unformatted 2-value /
//! 4-value (vecval) binary data; `$sscanf` returns EOF (-1) on empty
//! input and when the source or format contains x/z bits; the source
//! may be an unpacked array of byte.

use xezim::simulate;

#[test]
fn scan_binary_eof_and_byte_array_source() {
    let tmp = std::env::temp_dir().join(format!("xezim_scanbin_{}.bin", std::process::id()));
    let path = tmp.to_string_lossy().replace('\\', "/");
    let src = format!(
        r#"
module top;
  int i, code, fd;
  string raw, s;
  logic [7:0] v, f;
  byte b[4];
  initial begin
    raw = {{8'hFF, 8'hFF, 8'hFF, 8'hFF}};
    i = 0; code = $sscanf(raw, "%u", i);
    $display("T|u code=%0d i=%0d", code, i);
    s = $sformatf("%u", 32'h01020304);
    i = 0; code = $sscanf(s, "%u", i);
    $display("T|urt len=%0d code=%0d i=%h", s.len(), code, i);
    s = $sformatf("%u", 32'h01020300);
    i = 0; code = $sscanf(s, "%u", i);
    $display("T|leading code=%0d i=%h", code, i);
    fd = $fopen("{path}", "wb"); $fwrite(fd, "%u", 32'd5); $fclose(fd);
    fd = $fopen("{path}", "rb"); i = -99; code = $fscanf(fd, "%u", i); $fclose(fd);
    $display("T|fu code=%0d i=%0d", code, i);
    fd = $fopen("{path}", "wb"); $fwrite(fd, "%z", 8'hx5); $fclose(fd);
    fd = $fopen("{path}", "rb"); v = 8'h00; code = $fscanf(fd, "%z", v); $fclose(fd);
    $display("T|fz code=%0d v=%b", code, v);
    i = 99; code = $sscanf("", "%d", i);
    $display("T|empty code=%0d i=%0d", code, i);
    f = 8'h1x; i = 99; code = $sscanf(f, "%d", i);
    $display("T|xsrc code=%0d i=%0d", code, i);
    code = $sscanf("10", f, i);
    $display("T|xfmt code=%0d i=%0d", code, i);
    b[0] = 8'h31; b[1] = 8'h30; b[2] = 0; b[3] = 0;
    i = 0; code = $sscanf(b, "%d", i);
    $display("T|bytes code=%0d i=%0d", code, i);
  end
endmodule
"#
    );
    let sim = simulate(&src, 10).expect("sim");
    let _ = std::fs::remove_file(&tmp);
    let out = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect::<Vec<_>>()
        .join("\n");
    for want in [
        "T|u code=1 i=-1",
        "T|urt len=4 code=1 i=01020304",
        "T|leading code=1 i=01020300",
        "T|fu code=1 i=5",
        "T|fz code=1 v=xxxx0101",
        "T|empty code=-1 i=99",
        "T|xsrc code=-1 i=99",
        "T|xfmt code=-1 i=99",
        "T|bytes code=1 i=10",
    ] {
        assert!(out.contains(want), "missing {want}:\n{out}");
    }
}
