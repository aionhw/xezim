//! §10.7, §11.8.1: a store extends its value to the target's width by the
//! value's own signedness. In natively compiled blocks (`XEZIM_JIT=1`, with
//! or without `XEZIM_AOT=1`) a nonblocking store of a signed value narrower
//! than its target zero-extended it: `v <= s` with a 2-bit `s` of -2 wrote
//! 8'h02.

fn run(src: &str, jit: &str, aot: &str) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_native_signed_stores_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write temporary design");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(&path)
        .env("XEZIM_JIT", jit)
        .env("XEZIM_JIT_EAGER", "1")
        .env("XEZIM_AOT", aot)
        .output()
        .expect("run design");
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    text
}

/// Stores of narrow signed values into whole variables, constant and
/// run-time ranges and array elements, with ascending and descending ranges,
/// of a constant, and of an element of a signed array (`v7 <= sm[i]`). The
/// native backends match the interpreter; a sign bit of x extends as x. The
/// values match Icarus Verilog 13.0, and Verilator 5.054 where they hold no
/// x.
#[test]
fn native_stores_extend_a_narrow_signed_value_by_its_sign() {
    let src = r#"
module top;
  logic clk = 0; int i = 3; int e = 4;
  logic signed [1:0] s2 = -2; logic signed [2:0] s3 = -3; logic signed [1:0] sx = 2'sbx0; logic [1:0] u2 = 2'b10;
  logic signed [3:0] sm [0:3]; logic [0:7] sa [0:3]; logic [7:0] sd [0:3];
  logic [7:0] v0 = 0, v1 = 0, v2 = 0, v3 = 0, v4 = 0, v5 = 0, v6 = 0, v7 = 0;
  logic [0:7] a0 = 0, a1 = 0, a2 = 0;
  logic [15:0] p0 = 0, p1 = 0, p2 = 0, p3 = 0; logic [0:15] q0 = 0, q1 = 0, q2 = 0, q3 = 0;
  logic [7:0] n0 [0:3], n1 [0:3], b0 [0:3], b1 [0:3]; logic [0:7] na [0:3], ba [0:3];
  logic [11:0] r0 = 0, r1 = 0; logic [7:0] d0 = 0, d1 = 0;
  always @(posedge clk) v0 <= s2;
  always @(posedge clk) v1 = s3;
  always @(posedge clk) v2 <= sx;
  always @(posedge clk) v3 <= $signed(u2);
  always @(posedge clk) v4 <= 2'sb10;
  always @(posedge clk) begin v5 = s2; v6 <= s3; end
  always @(posedge clk) v7 <= sm[i];
  always @(posedge clk) a0 <= s2;
  always @(posedge clk) a1 = s3;
  always @(posedge clk) a2 <= sx;
  always @(posedge clk) p0[11:4] <= s2;
  always @(posedge clk) p1[11:4] = s3;
  always @(posedge clk) p2[i +: 8] <= s2;
  always @(posedge clk) p3[e +: 8] = s3;
  always @(posedge clk) q0[4:11] <= s2;
  always @(posedge clk) q1[4:11] = s3;
  always @(posedge clk) q2[i +: 8] <= s2;
  always @(posedge clk) q3[e +: 8] = sx;
  always @(posedge clk) begin n0[1] <= s2; n1[i] <= s3; na[i] <= s2; end
  always @(posedge clk) begin b0[2] = s2; b1[i] = s3; ba[i] = sx; end
  always @(posedge clk) begin sd[i] <= sm[1]; sa[i] <= sm[2]; end
  always @(posedge clk) r0 <= #1 s3;
  always @(posedge clk) r1[9:2] <= #1 s2;
  always @(posedge clk) #1 d0 = s2;
  always @(posedge clk) d1 <= s2 + s3;
  initial begin
    foreach (n0[k]) begin
      n0[k] = 0; n1[k] = 0; b0[k] = 0; b1[k] = 0; na[k] = 0; ba[k] = 0; sd[k] = 0; sa[k] = 0;
    end
    sm[0] = -1; sm[1] = -2; sm[2] = -7; sm[3] = -8;
    #1 clk = 1; #3;
    $display("S v %h %h %h %h %h %h %h %h", v0, v1, v2, v3, v4, v5, v6, v7);
    $display("S a %h %h %h", a0, a1, a2);
    $display("S p %h %h %h %h q %h %h %h %h", p0, p1, p2, p3, q0, q1, q2, q3);
    $display("S n %h %h %h b %h %h %h", n0[1], n1[3], na[3], b0[2], b1[3], ba[3]);
    $display("S s %h %h r %h %h d %h %h", sd[3], sa[3], r0, r1, d0, d1);
    $finish;
  end
endmodule
"#;
    let want = [
        "S v fe fd xX fe fe fe fd f8",
        "S a fe fd xX",
        "S p 0fe0 0fd0 07f0 0fd0 q 0fe0 0fd0 1fc0 0xX0",
        "S n fe fd fe b fe fd xX",
        "S s fe f9 r ffd 3f8 d fe fb",
    ];
    for (jit, aot) in [("0", "0"), ("1", "0"), ("1", "1")] {
        let text = run(src, jit, aot);
        assert!(
            !cfg!(feature = "jit") || !text.contains("init failed"),
            "{text}"
        );
        for w in want {
            assert!(
                text.lines().any(|l| l == w),
                "XEZIM_JIT={jit} XEZIM_AOT={aot}: missing {w:?}:\n{text}"
            );
        }
    }
}

/// §11.8.1: a bit- or part-select is unsigned, of a signed variable too, so a
/// store zero-extends it. Each case arm reuses the register that held a signed
/// value in the arm before it.
#[test]
fn native_stores_zero_extend_a_select_after_a_signed_value() {
    let src = r#"
module top;
  logic clk = 0; logic sel = 1; int i = 1, j = 4;
  logic signed [3:0] s4 = -6; logic signed s1 = 1; logic signed [7:0] w = 8'shca;
  logic signed [7:0] m [0:1] = '{8'sh8c, 8'shca};
  logic [7:0] a [0:1], b [0:1]; logic [7:0] c = 0, d = 0, e = 0, f = 0, g = 0, h = 0;
  always @(posedge clk) case (sel) 1'b0: a[i] <= s4; 1'b1: a[i] <= w[3:0]; endcase
  always @(posedge clk) case (sel) 1'b0: b[1] = s4; 1'b1: b[1] = w[3:0]; endcase
  always @(posedge clk) case (sel) 1'b0: c <= s4; 1'b1: c <= w[7:4]; endcase
  always @(posedge clk) case (sel) 1'b0: d <= s1; 1'b1: d <= w[7]; endcase
  always @(posedge clk) case (sel) 1'b0: e <= s4; 1'b1: e <= m[i][3:0]; endcase
  always @(posedge clk) case (sel) 1'b0: f <= s4; 1'b1: f <= w[j +: 4]; endcase
  always @(posedge clk) case (sel) 1'b0: g <= s4; 1'b1: g <= m[i][j +: 4]; endcase
  always @(posedge clk) case (sel) 1'b0: h <= s1; 1'b1: h <= m[i][j + 3]; endcase
  initial begin
    foreach (a[k]) begin a[k] = 0; b[k] = 0; end
    #1 clk = 1; #1 $display("U %h %h %h %h %h %h %h %h", a[1], b[1], c, d, e, f, g, h);
    clk = 0; sel = 0;
    #1 clk = 1; #1 $display("S %h %h %h %h %h %h %h %h", a[1], b[1], c, d, e, f, g, h);
    $finish;
  end
endmodule
"#;
    for (jit, aot) in [("0", "0"), ("1", "0"), ("1", "1")] {
        let text = run(src, jit, aot);
        assert!(
            !cfg!(feature = "jit") || !text.contains("init failed"),
            "{text}"
        );
        for w in ["U 0a 0a 0c 01 0a 0c 0c 01", "S fa fa fa ff fa fa fa ff"] {
            assert!(
                text.lines().any(|l| l == w),
                "XEZIM_JIT={jit} XEZIM_AOT={aot}: missing {w:?}:\n{text}"
            );
        }
    }
}

/// §6.8, §10.7, §13.4.1: a local or a function's result written on both
/// sides of a branch, by a signed value on one and an unsigned select on the
/// other, holds its declared type after the join, and a store extends it by
/// that type. The values are Verilator's.
#[test]
fn native_stores_after_branches_extend_by_the_declared_type() {
    let src = r#"
module top; logic clk = 0; logic [1:0] sel; int i; logic signed [3:0] s4; logic [7:0] u8; logic signed [7:0] s8;
  logic [15:0] v0, v1, v2, v3, v4, v5, v6, v7, v8, v9;
  function automatic logic [7:0] fu(input logic c, input logic signed [3:0] a, input logic [7:0] b); if (c) return a; else return b[3:0]; endfunction
  function automatic logic signed [7:0] fs(input logic c, input logic signed [3:0] a, input logic [7:0] b); if (c) return a; else return b[3:0]; endfunction
  function automatic logic [15:0] fl(input logic c, input logic signed [3:0] a, input logic [7:0] b); logic [7:0] loc; if (c) loc = a; else loc = b[3:0]; fl = loc; endfunction
  function automatic logic [15:0] fls(input logic c, input logic signed [3:0] a, input logic [7:0] b); logic signed [7:0] loc; if (c) loc = b[3:0]; else loc = a; return loc; endfunction
  always @(posedge clk) begin automatic logic [7:0] loc; if (sel[0]) loc = s4; else loc = u8[3:0]; v0 <= loc; end
  always @(posedge clk) begin automatic logic signed [7:0] loc; if (sel[0]) loc = u8[3:0]; else loc = s4; v1 <= loc; end
  always @(posedge clk) begin automatic logic signed [5:0] loc; case (sel) 0: loc = s4; 1: loc = u8[5:2]; 2: loc = s8[i +: 3]; default: loc = s8; endcase v2 <= loc; end
  always @(posedge clk) begin automatic logic [5:0] loc; case (sel) 0: loc = s4; 1: loc = u8[5:2]; 2: loc = s8[3:0]; default: loc = s8; endcase v3 <= loc; end
  always @(posedge clk) begin v4 <= fu(sel[0], s4, u8); v5 <= fs(sel[1], s4, u8); v6 <= fl(sel[0], s4, u8); v7 <= fls(sel[1], s4, u8); end
  always @(posedge clk) begin automatic logic signed [3:0] t; t = sel[0] ? s4 : s8[3:0]; v8 <= sel[1] ? t : s4; end
  always @(posedge clk) begin automatic int k; k = 0; for (int j = 0; j < 2; j++) if (sel[j]) k = k + s4; else k = k + u8[3:0]; v9 <= k; end
  initial begin for (int k = 0; k < 16; k++) begin sel = k; i = (k / 4) % 4; s4 = k * 7; u8 = k * 37; s8 = k * 91; #1 clk = 1; #1 clk = 0; $display("T %0d %h %h %h %h %h %h %h %h %h %h", k, v0, v1, v2, v3, v4, v5, v6, v7, v8, v9); end $finish; end endmodule
"#;
    let want = [
        "T 0 0000 0000 0000 0000 0000 0000 0000 0000 0000 0000",
        "T 1 0007 0005 0009 0009 0007 0005 0007 0007 0007 000c",
        "T 2 000a fffe 0006 0006 000a fffe 000a 000a 0006 0008",
        "T 3 0005 000f 0011 0011 0005 0005 0005 000f 0005 000a",
        "T 4 0004 fffc fffc 003c 0004 0004 0004 fffc fffc 0008",
        "T 5 0003 0009 000e 000e 0003 0009 0003 0003 0003 000c",
        "T 6 000e fffa 0001 0002 000e fffa 000e 000e 0002 0008",
        "T 7 0001 0003 fffd 003d 0001 0001 0001 0003 0001 0002",
        "T 8 0008 fff8 fff8 0038 0008 0008 0008 fff8 fff8 0010",
        "T 9 00ff 000d 0003 0003 00ff 000d 00ff ffff ffff 000c",
        "T 10 0002 0006 0003 000e 0002 0006 0002 0002 fffe 0008",
        "T 11 00fd 0007 ffe9 0029 00fd fffd 00fd 0007 fffd fffa",
        "T 12 000c 0004 0004 0004 000c 000c 000c 0004 0004 0018",
        "T 13 00fb 0001 0008 0008 00fb 0001 00fb fffb fffb fffc",
        "T 14 0006 0002 0007 000a 0006 0002 0006 0006 fffa 0008",
        "T 15 00f9 000b 0015 0015 00f9 fff9 00f9 000b fff9 fff2",
    ];
    for (jit, aot) in [("0", "0"), ("1", "0"), ("1", "1")] {
        let text = run(src, jit, aot);
        let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T ")).collect();
        assert_eq!(got, want, "XEZIM_JIT={jit} XEZIM_AOT={aot}:\n{text}");
    }
}

/// §10.7, §12.5: a `case` whose arms assign constants to one variable, lowered
/// to a table, stores each constant extended by its own sign. The values are
/// Verilator's.
#[test]
fn native_case_tables_extend_each_entry_by_its_own_sign() {
    let src = r#"
module top; logic clk = 0; logic [1:0] sel; logic [7:0] y0, y1, y2; logic [15:0] v0, v1, v2;
  always @(posedge clk) begin case (sel) 2'd0: y0 = 4'sb1010; 2'd1: y0 = 4'sd3; 2'd2: y0 = -4'sd2; default: y0 = 4'sb1000; endcase v0 <= y0; end
  always @(posedge clk) begin case (sel) 2'd0: y1 = 4'sb1010; 2'd1: y1 = 4'd13; 2'd2: y1 = 6'sb100001; default: y1 = 3'sb101; endcase v1 <= y1; end
  always @(posedge clk) begin automatic logic signed [11:0] t; case (sel) 2'd0: t = 4'sb1010; 2'd1: t = 4'd13; 2'd2: t = 6'sb100001; default: t = 3'sb101; endcase v2 <= t; end
  initial begin for (int k = 0; k < 4; k++) begin sel = k; #1 clk = 1; #1 clk = 0; $display("T %0d %h %h %h", k, v0, v1, v2); end $finish; end endmodule
"#;
    let want = [
        "T 0 00fa 00fa fffa",
        "T 1 0003 000d 000d",
        "T 2 00fe 00e1 ffe1",
        "T 3 00f8 00fd fffd",
    ];
    for (jit, aot) in [("0", "0"), ("1", "0"), ("1", "1")] {
        let text = run(src, jit, aot);
        let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T ")).collect();
        assert_eq!(got, want, "XEZIM_JIT={jit} XEZIM_AOT={aot}:\n{text}");
    }
}

/// §10.7: a nonblocking store into an array element extends a signed value
/// whose sign bit is x or z by that bit. The values match Icarus Verilog 13.0.
#[test]
fn element_stores_extend_an_x_sign_bit() {
    let src = r#"
module top;
  logic clk = 0; int i = 1;
  logic signed [6:0] s3 = 7'bx01101x; logic signed [1:0] s2 = 2'sbz0;
  logic [25:0] a [0:3], b [0:3], c [0:3]; logic [0:25] d [0:3]; logic [25:0] v;
  always @(posedge clk) a[0] <= s3;
  always @(posedge clk) b[i] <= s3;
  always @(posedge clk) c[i + 1] <= s2;
  always @(posedge clk) d[3] <= s2;
  always @(posedge clk) v <= s3;
  initial begin
    foreach (a[q]) begin a[q] = 0; b[q] = 0; c[q] = 0; d[q] = 0; end
    #1 clk = 1; #1;
    $display("T %b %b %b", a[0], b[1], v);
    $display("T %b %b", c[2], d[3]);
    $finish;
  end
endmodule
"#;
    let want = [
        "T xxxxxxxxxxxxxxxxxxxx01101x xxxxxxxxxxxxxxxxxxxx01101x xxxxxxxxxxxxxxxxxxxx01101x",
        "T zzzzzzzzzzzzzzzzzzzzzzzzz0 zzzzzzzzzzzzzzzzzzzzzzzzz0",
    ];
    for (jit, aot) in [("0", "0"), ("1", "0"), ("1", "1")] {
        let text = run(src, jit, aot);
        let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T ")).collect();
        assert_eq!(got, want, "XEZIM_JIT={jit} XEZIM_AOT={aot}:\n{text}");
    }
}

/// §10.7: so does one into a part of a vector or of an array element. The
/// values match Icarus Verilog 13.0.
#[test]
fn part_stores_extend_an_x_sign_bit() {
    let src = r#"
module top;
  logic clk = 0; int j = 3;
  logic signed [2:0] sx = 3'bx01; logic [2:0] ux = 3'bz01;
  logic [15:0] t1 = 0, t2 = 0, t3 = 0, t4 = 0; logic [0:15] t5 = 0; logic [15:0] m [0:3];
  always @(posedge clk) t1[13:6] <= sx;
  always @(posedge clk) t2[13:6] <= $signed(ux);
  always @(posedge clk) t3[j +: 8] <= sx;
  always @(posedge clk) t4[13:6] = sx;
  always @(posedge clk) t5[2:9] <= sx;
  always @(posedge clk) m[1][j +: 8] <= sx;
  initial begin
    m[1] = 0;
    #1 clk = 1; #1;
    $display("T %b %b %b", t1, t2, t3);
    $display("T %b %b %b", t4, t5, m[1]);
    $finish;
  end
endmodule
"#;
    let want = [
        "T 00xxxxxx01000000 00zzzzzz01000000 00000xxxxxx01000",
        "T 00xxxxxx01000000 00xxxxxx01000000 00000xxxxxx01000",
    ];
    for (jit, aot) in [("0", "0"), ("1", "0"), ("1", "1")] {
        let text = run(src, jit, aot);
        let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T ")).collect();
        assert_eq!(got, want, "XEZIM_JIT={jit} XEZIM_AOT={aot}:\n{text}");
    }
}
