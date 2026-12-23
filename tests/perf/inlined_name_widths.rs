//! §11.6.1, §23.9: a formal, local or loop variable of a function hides a
//! module signal of its name, so its declared width sizes the expressions
//! that read it. An inlined body took the signal's width: beside a 4-bit
//! module `k`, `(k - 1) >> 32` of a `longint k` formal was formed at 32 bits
//! and gave 0. The values match Icarus Verilog 13.0 and Verilator 5.038.

#[test]
fn formals_and_locals_size_expressions_before_signals_of_their_names() {
    let dir = std::env::temp_dir().join(format!("xezim_inlined_widths_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(
        &path,
        r#"
module top;
  // A 4-bit, a signed, a wide and a 1-bit signal with the names of formals and locals.
  logic [3:0] k = '1;
  logic signed [7:0] s = '1;
  logic [63:0] wide = '1;
  logic q = 1;
  longint L = 64'h3_0000_0002;
  logic [31:0] r0, r1, r2, r3, r4, r5, r6;
  logic [63:0] r7;
  logic [15:0] r8, r9;
  function automatic logic [31:0] shift(longint k); return (k - 1) >> 32; endfunction
  function automatic logic [31:0] unsign(logic [7:0] s); return s >>> 1; endfunction
  function automatic logic [31:0] sign(logic signed [7:0] k); return k >>> 1; endfunction
  function automatic logic [31:0] narrow(logic [3:0] wide); return ~wide >> 1; endfunction
  function automatic logic [31:0] less(logic [7:0] s, logic [7:0] k); return s < k ? 1 : 2; endfunction
  function automatic logic [31:0] join2(logic [15:0] q); return {q, 4'h0} + {4'h0, q}; endfunction
  function automatic logic [31:0] local1(longint n); longint k; k = n; return (k + 1) >>> 32; endfunction
  function automatic logic [63:0] parts(logic [31:0] k); return {(k + 32'd1), (k << 4)}; endfunction
  function automatic logic [15:0] loop1(logic [15:0] k);
    for (longint q = 64'h1_0000_0000; q < 64'h1_0000_0001; q++) loop1 = k + (q >> 32);
  endfunction
  function automatic logic [15:0] store(logic [15:0] n); logic [15:0] k; k = n + 16'd1; return k; endfunction
  always_comb begin r0 = shift(L); r1 = unsign(8'h85); r2 = sign(8'sh85); r3 = narrow(4'h3); end
  always_comb begin r4 = less(8'h80, 8'h01); r5 = join2(16'habcd); r6 = local1(L); end
  always_comb begin r7 = parts(32'h12345678); r8 = loop1(16'h100); r9 = store(16'habff); end
  initial begin
    #1 $display("T %h %h %h %h %h", r0, r1, r2, r3, r4);
    $display("T %h %h %h %h %h", r5, r6, r7, r8, r9);
    $finish;
  end
endmodule
"#,
    )
    .expect("write temporary design");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(&path)
        .output()
        .expect("run design");
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout);
    let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T ")).collect();
    assert_eq!(
        got,
        [
            "T 00000003 00000042 ffffffc2 7ffffffe 00000002",
            "T 000b689d 00000003 1234567923456780 0101 ac00",
        ],
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
