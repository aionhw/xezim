//! §6.21, §13.4: the names a function or task declares keep their declared
//! widths where the calling module has wider signals of the same names.

use std::process::Command;

/// The lines that `src` prints.
fn run(tag: &str, src: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("xezim_name_widths_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tb.sv");
    std::fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "top", path.to_str().unwrap(), "--no-cache"])
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

/// Icarus's values: a function per kind of name, called from a continuous
/// assign, `always_comb` and a clocked block. Verilator's too, without the
/// module's `result`, which it rejects beside the function of that name.
#[test]
fn an_inlined_functions_names_hide_the_modules_widths() {
    let src = r#"
package p;
  typedef struct packed { logic [3:0] k, m; } s_t;
  function automatic logic formal(input logic [7:0] w); return ~w == 4'h3; endfunction
  function automatic logic local_(input logic [7:0] v); logic [7:0] w; w = v; return ~w == 4'h3; endfunction
  function automatic logic [7:0] result(input logic [7:0] v); result = v; result = {7'd0, ~result == 4'h3}; endfunction
  function automatic logic member(input s_t w); return ~w == 8'h03 && ~w.m == 4'h3; endfunction
  function automatic logic sign(input logic [7:0] v); byte w; w = v; return -w == 8'h04; endfunction
  function automatic logic [15:0] concat(input logic [7:0] w); return {8'h0, w << 4 >> 4}; endfunction
  function automatic logic loop(input logic [7:0] v);
    loop = 0;
    for (int i = 0; i < 2; i++) loop |= (~i == 32'hffff_fffe) && v[0];
  endfunction
endpackage
module top;
  import p::*;
  logic [13:0] w = '1, i = '1, result = '1;
  logic [7:0] v; logic clk = 0;
  wire [22:0] a; logic [22:0] c, q;
  function automatic logic own(input logic [7:0] w); return ~w == 4'h3; endfunction
  assign a = {concat(v), own(v), loop(v), sign(v), member(v), 1'(p::result(v)), local_(v), formal(v)};
  always_comb c = {concat(v), own(v), loop(v), sign(v), member(v), 1'(p::result(v)), local_(v), formal(v)};
  always @(posedge clk) q <= {concat(v), own(v), loop(v), sign(v), member(v), 1'(p::result(v)), local_(v), formal(v)};
  initial begin
    v = 8'hfc; #1 clk = 1; #1 clk = 0; $display("%h %h %b %b", v, a[22:7], a[6:0], {a == c, a == q});
    v = 8'h01; #1 clk = 1; #1 clk = 0; $display("%h %h %b %b", v, a[22:7], a[6:0], {a == c, a == q});
    v = 8'hf0; #1 clk = 1; #1 clk = 0; $display("%h %h %b %b", v, a[22:7], a[6:0], {a == c, a == q});
  end
endmodule
"#;
    let rows = run("inlined", src);
    let rows: Vec<&String> = rows.iter().filter(|l| l.ends_with(" 11")).collect();
    assert_eq!(
        rows,
        ["fc 000c 1011111 11", "01 0001 0100000 11", "f0 0000 0000000 11"]
    );
}

/// Verilator's values, for calls made in an `initial` block.
#[test]
fn a_called_subroutines_names_hide_the_modules_widths() {
    let src = r#"
module top;
  logic [13:0] w = '1, i = '1;
  logic [7:0] v = 8'hfc; logic r;
  function automatic logic formal(input logic [7:0] w); return ~w == 4'h3; endfunction
  function automatic logic local_(input logic [7:0] a); logic [7:0] w; w = a; return ~w == 4'h3; endfunction
  function logic static_(input logic [7:0] a); logic [7:0] w; w = a; return ~w == 4'h3; endfunction
  function automatic logic [15:0] shift(input logic [7:0] w); return {8'h0, w << 4 >> 4}; endfunction
  function automatic logic loop(input logic [7:0] a);
    loop = 0;
    for (byte i = 0; i < 2; i++) loop |= ~i == 8'hfe;
  endfunction
  task automatic t(input logic [7:0] a, output logic r); logic [7:0] w; w = a; r = ~w == 4'h3; endtask
  initial begin
    #1 t(v, r);
    $display("T %b %b %b %h %b %b", formal(v), local_(v), static_(v), shift(v), loop(v), r);
    $display("T %b", ~w == 4'h3);
  end
endmodule
"#;
    let rows = run("called", src);
    let rows: Vec<&String> = rows.iter().filter(|l| l.starts_with("T ")).collect();
    assert_eq!(rows, ["T 1 1 1 000c 1 1", "T 0"]);
}
