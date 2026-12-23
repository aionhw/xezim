//! §7.4.1, §7.4.2, §11.5.1: a bit- or part-select of an element of an
//! unpacked array (`logic [0:7] m [4]; m[i][2]`) names a label of the
//! element's packed range. When that range is ascending or does not start
//! at 0 the label has to be mapped to a bit, and such reads stayed on the
//! AST interpreter: every continuous assign reading one was an AST entry
//! (`contassign_ast`), and every procedural statement a fallback
//! (`bit_sel_base_maps`, `range_sel_base_maps`). The values below match
//! Icarus Verilog 13.0, including the labels outside the range and the x
//! index, which read x.

fn run(src: &str, env: (&str, &str)) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_ascending_elem_selects_{}_{}",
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
        .env(env.0, env.1)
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

/// `name=<n>` from the `[PROF] entry_hist` line; 0 when the kind is absent.
fn entry_hist(text: &str, kind: &str) -> u64 {
    let line = text
        .lines()
        .find(|l| l.starts_with("[PROF] entry_hist"))
        .unwrap_or_else(|| panic!("missing entry_hist:\n{text}"));
    line.split_whitespace()
        .find_map(|tok| tok.strip_prefix(&format!("{kind}=")))
        .map(|n| n.parse().expect("count"))
        .unwrap_or(0)
}

/// Continuous assigns reading constant and dynamic bits, constant
/// part-selects and indexed part-selects of elements declared `[0:7]`,
/// `[3:10]` and `[8:1]`, while an `always_ff` writes some of those bits.
/// All of the assigns compile.
#[test]
fn continuous_reads_of_ascending_elements_compile() {
    let text = run(
        r#"
module top;
  logic       clk = 0;
  logic [0:7] m  [0:3];
  logic [3:10] oa [0:1];
  logic [8:1] da [0:1];
  integer j;
  logic [1:0] k;
  wire [0:3] r0 = {m[0][0], m[0][7], m[1][j], m[k][2]};
  wire [0:3] r1 = m[1][2:5];
  wire [0:5] r2 = {m[2][j +: 2], m[2][j -: 2], m[3][1 +: 2]};
  wire [0:2] r3 = {oa[0][3], oa[0][10], oa[1][j+3]};
  wire [0:3] r4 = {oa[1][4:5], oa[0][j +: 2]};
  wire [0:3] r5 = {da[0][8], da[0][1], da[1][j], da[1][j+5]};
  wire [0:2] r6 = {m[0][12], m[0][j+8], da[0][0]};
  wire [0:1] r7 = {m[0][1'bx], m[k^2'bxx][0]};
  always @(posedge clk) begin
    m[0][j] <= ~m[0][j];
    m[1][j +: 2] <= 2'b10;
    oa[0][j + 3] <= 1'b0;
    da[1][j + 1] <= 1'b0;
  end
  initial begin
    m[0] = 8'b1001_0110; m[1] = 8'b0011_1010; m[2] = 8'b1100_0101; m[3] = 8'b0101_1001;
    oa[0] = 8'b1110_0001; oa[1] = 8'b0010_1101;
    da[0] = 8'b1000_0110; da[1] = 8'b0111_1011;
    j = 2; k = 1;
    #1 $display("t1 %b %b %b %b %b %b %b %b", r0, r1, r2, r3, r4, r5, r6, r7);
    clk = 1; #1;
    $display("t2 %b %b %b %b %b %b %b", m[0], m[1], oa[0], da[1], r0, r2, r4);
    j = 5; k = 3; clk = 0; #1;
    $display("t3 %b %b %b %b %b %b %b %b", r0, r1, r2, r3, r4, r5, r6, r7);
    clk = 1; #1;
    $display("t4 %b %b %b %b %b %b %b", m[0], m[1], oa[0], da[1], r0, r2, r4);
    $finish;
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    for want in [
        "t1 1011 1110 001010 111 01x1 1011 xxx xx",
        "t2 10110110 00101010 11000001 01111011 1011 001010 01x1",
        "t3 1000 1010 100110 111 0100 101x xxx xx",
        "t4 10110010 00101100 11000001 01011011 1010 100110 0100",
    ] {
        assert!(text.contains(want), "missing `{want}`:\n{text}");
    }
    assert_eq!(entry_hist(&text, "contassign_ast"), 0, "{text}");
    assert!(entry_hist(&text, "contassign_c") > 0, "{text}");
}

/// The same reads in an `always @*` block compile, so none of its
/// statements falls back to the interpreter.
#[test]
fn procedural_reads_of_ascending_elements_compile() {
    let text = run(
        r#"
module top;
  logic [0:7] m  [0:3];
  logic [3:10] oa [0:1];
  integer j;
  logic [1:0] k;
  logic [5:0] p;
  always @* begin
    p[5] = m[1][j];
    p[4:3] = m[k][j +: 2];
    p[2] = oa[1][j + 4];
    p[1] = m[3][9];
    p[0] = ^m[2][1:6];
  end
  initial begin
    m[0] = 8'b1001_0110; m[1] = 8'b0011_1010; m[2] = 8'b1100_0101; m[3] = 8'b0101_1001;
    oa[0] = 8'b1110_0001; oa[1] = 8'b0010_1101;
    j = 2; k = 1;
    #1 $display("p1 %b", p);
    j = 5; k = 3; #1 $display("p2 %b", p);
    m[2][3] = 1'b1; m[1][5] = 1'b0; #1 $display("p3 %b", p);
  end
endmodule
"#,
        ("XEZIM_FALLBACK_SITES", "1"),
    );
    for want in ["p1 1110x0", "p2 0000x0", "p3 0000x1"] {
        assert!(text.contains(want), "missing `{want}`:\n{text}");
    }
    assert!(!text.contains("[FALLBACK]"), "{text}");
}

/// §11.5.1, §11.6.1: a constant index or bound of a select of such an
/// element is taken at its own width and sign (`P7 + 3'd1` on a 3-bit `P7`
/// of 7 is label 0, `3'sb111` is -1), an x parameter reads x, and a
/// run-time index maps against a negative bound at its own width. Folding
/// in 32-bit integers read the wrong bit for those. Icarus Verilog 13.0
/// reads label -9 for the unsigned index 2^32 - 9; that index is outside
/// `[-10:-3]` and reads x.
#[test]
fn element_select_indices_take_their_own_width() {
    let text = run(
        r#"
module top;
  localparam logic [2:0] PU = 3'd1;
  localparam logic [2:0] P7 = 3'd7;
  localparam logic [3:0] PX = 4'bx;
  localparam bit [63:0] PW = 64'h1_0000_0003;
  logic [0:7] m [0:1];
  logic [-10:-3] n [0:1];
  longint li = -9;
  logic [31:0] big = 32'hFFFF_FFF7;
  wire r1 = m[0][P7 + 3'd1];
  wire r2 = m[0][-3'd1];
  wire r3 = m[1][PU - 3'd4];
  wire r4 = m[0][3'sb111];
  wire r5 = m[0][33'h1_0000_0003];
  wire r6 = m[0][PW];
  wire r7 = m[0][PX];
  wire [1:0] r8 = m[1][P7 + 3'd2 +: 2];
  wire [1:0] r9 = m[1][~3'd6 : 3'd2];
  wire [1:0] r10 = m[0][PX +: 2];
  wire r11 = n[0][li];
  wire r12 = n[1][big];
  wire [1:0] r13 = n[0][li -: 2];
  logic p1, p2, p3, p4;
  logic [1:0] p5;
  initial begin
    m[0] = 8'b1000_0011; m[1] = 8'b0110_0100; n[0] = 8'b0100_0000; n[1] = 8'b1111_1111;
    #1;
    p1 = m[0][P7 + 3'd1]; p2 = m[0][3'sb111]; p3 = m[0][PX]; p4 = n[0][li]; p5 = m[1][P7 + 3'd2 +: 2];
    $display("v1 %b %b %b %b %b %b %b", r1, r2, r3, r4, r5, r6, r7);
    $display("v2 %b %b %b %b %b %b", r8, r9, r10, r11, r12, r13);
    $display("v3 %b %b %b %b %b", p1, p2, p3, p4, p5);
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    for want in ["v1 1 1 1 x x x x", "v2 11 11 xx 1 x 01", "v3 1 x x 1 11"] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
}

/// §7.4.1, §11.5.1: an unsigned run-time index is never negative, so on an
/// element with negative labels a large one reads x. Taken at the index's
/// own width, `R - i` wrapped onto a negative label when only the left
/// bound was negative: `32'hffff_fff7` read label -9 of `[-10:20]`, and
/// `33'h1_ffff_fffe` and `3'd2 - 32'd4` label -2 of `[-4:3]`. Icarus Verilog
/// 13.0 reads those labels too; §11.5.1 reads x outside the address range.
/// A select of an element with a negative label keeps the interpreter
/// (`elem_slot_exact`).
#[test]
fn unsigned_indices_on_elements_with_negative_labels() {
    let text = run(
        r#"
module top;
  localparam logic [31:0] P4 = 32'd4;
  logic [-10:20] v [0:1];
  logic [-4:3] c [0:1];
  logic [31:0] k = 32'hffff_fff7;
  logic [31:0] kp = 32'd5;
  logic [32:0] u = 33'h1_ffff_fffe;
  logic [2:0] k3 = 3'd2;
  wire r1 = v[0][k];
  wire r2 = v[0][kp];
  wire r3 = c[1][u];
  wire r4 = c[1][k3 - P4];
  wire [1:0] r5 = c[1][u -: 2];
  logic p1, p2, p3;
  initial begin
    v[0] = '1; v[1] = '1; c[0] = '1; c[1] = '1;
    #1;
    p1 = v[0][k]; p2 = c[1][u]; p3 = c[1][k3 - P4];
    $display("w1 %b %b %b %b %b", r1, r2, r3, r4, r5);
    $display("w2 %b %b %b", p1, p2, p3);
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    for want in ["w1 x 1 x x xx", "w2 x x x"] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
}

/// §11.5.1: the select instructions take a run-time slot as 32 bits, so an
/// element select whose slot can pass that keeps the interpreter and reads
/// x, as it did before: a 32-bit unsigned base that wraps to just past the
/// element (`32'hffff_ffff +: 2` read label 0 as label 2^32), a 33-bit
/// index (`33'sh1 - 33'h1_0000_0000` read bit 62), a 64-bit one
/// (`-64'sd4 >> 1` read a byte) and a 32-bit index on an element with a
/// negative label (`32'hffff_fffc` read label -4 of `[-1:-4]`). Icarus
/// Verilog 13.0 truncates all four to 32 bits. Signed 32-bit and narrower
/// indices still compile.
#[test]
fn element_slots_past_32_bits_read_x() {
    let text = run(
        r#"
module top;
  localparam logic [32:0] P4 = 33'h1_0000_0000;
  logic [0:7] m [0:1];
  logic [8:1] n [0:1];
  logic [0:63] w [0:1];
  logic [0:15] s [0:1];
  logic [-1:-4] g [0:1];
  logic [31:0] k = 32'hffff_ffff;
  logic [31:0] kc = 32'hffff_fffc;
  logic signed [32:0] k5 = 33'sh1;
  logic signed [63:0] k3 = -64'sd4;
  int ki = -1;
  logic [2:0] j = 3'd6;
  wire [1:0] r1 = m[0][k +: 2];
  wire [2:0] r2 = n[0][k +: 3];
  wire r3 = w[0][k5 - P4];
  wire [7:0] r4 = s[1][k3 >> 1 +: 8];
  wire r5 = g[0][kc];
  wire [1:0] r6 = m[0][ki +: 2];
  wire r7 = m[1][k];
  wire [1:0] r8 = m[1][j +: 2];
  logic [1:0] p1;
  logic [2:0] p2;
  logic p3, p4;
  initial begin
    m[0] = '1; m[1] = '1; n[0] = '1; n[1] = '1; w[0] = '1; w[1] = '1;
    s[0] = '1; s[1] = '1; g[0] = '0; g[1] = '0;
    #1;
    p1 = m[0][k +: 2]; p2 = n[0][k +: 3]; p3 = w[0][k5 - P4]; p4 = g[0][kc];
    $display("u1 %b %b %b %b %b %b %b %b", r1, r2, r3, r4, r5, r6, r7, r8);
    $display("u2 %b %b %b %b", p1, p2, p3, p4);
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    for want in ["u1 xx xxx x xxxxxxxx x x1 x 11", "u2 xx xxx x x"] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
}

/// §11.5.1, §11.6.1: a constant bit-select index is evaluated at its own
/// width and sign and then names a label of the vector's range. Folded in
/// 32 bits with no sign, `v[-3]` on `logic [-3:12] v` and `a[-3'd2]` on
/// `logic [0:7] a` read x, `d[3'd6 + 3'd4]` read bit 10 of a byte (x), not
/// bit 2, and `e[P6 + 3'd3]` read label 9 of `[8:1]`. A literal index went
/// through the one-bit copy path, which read `d[3'sb111]` as `d[7]` and
/// `d[33'h1_0000_0002]` as `d[2]`; both name no bit of `d` and read x. So
/// do an x index and a label outside the range. The values match Icarus
/// Verilog 13.0, which also takes `-3'd2` on an element of `[0:7]`.
#[test]
fn constant_bit_select_indices_take_their_own_width() {
    let text = run(
        r#"
module top;
  localparam logic [2:0] P6 = 3'd6;
  localparam logic [3:0] PX = 4'bx;
  logic [-3:12] v = 16'h89e0;
  logic [7:0] d = 8'b1010_0110;
  logic [0:7] a = 8'b1010_0110;
  logic [8:1] e = 8'b1010_0110;
  logic [0:7] m [0:1];
  logic [-3:4] n [0:1];
  wire r1 = v[-3];
  wire r2 = v[12];
  wire r3 = d[(3'd6 + 3'd4)];
  wire r4 = a[-3'd2];
  wire r5 = e[P6 + 3'd3];
  wire r6 = d[PX];
  wire r7 = d[8];
  wire r8 = v[-4];
  wire r9 = d[3'sb111];
  wire r10 = d[33'h1_0000_0002];
  wire r11 = m[1][-3'd2];
  wire r12 = n[0][-3];
  wire r13 = n[1][P6 + 3'd3];
  logic p1, p2, p3, p4, p5, p6, p7, p8;
  always_comb begin
    p1 = v[-3]; p2 = d[(3'd6 + 3'd4)]; p3 = a[-3'd2]; p4 = e[P6 + 3'd3];
    p5 = d[33'h1_0000_0002]; p6 = d[3'sb111]; p7 = m[1][-3'd2]; p8 = n[0][-3];
  end
  initial begin
    m[0] = 8'b0; m[1] = 8'b0000_0010; n[0] = 8'b1000_0000; n[1] = 8'b0000_1000;
    #1;
    $display("b1 %b %b %b %b %b %b %b %b %b %b %b %b %b", r1, r2, r3, r4, r5, r6, r7, r8, r9, r10, r11, r12, r13);
    $display("b2 %b %b %b %b %b %b %b %b", p1, p2, p3, p4, p5, p6, p7, p8);
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    for want in ["b1 1 0 1 1 0 x x x x x 1 1 1", "b2 1 1 1 0 x x 1 1"] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
    assert_eq!(entry_hist(&text, "contassign_ast"), 0, "{text}");
}

/// §6.8, §13.4: a formal, local or function result declared signed with a
/// packed range other than `[N-1:0]` is signed, so a value read from it
/// sign-extends in a wider context. Inlined, such a variable had no type,
/// and its value kept the sign of whatever was written to it: `return z`
/// of `logic signed [-2:5] z` into `logic [15:0]` gave `16'h00fe` for
/// `8'hfe`, `z < 0` was false, and `fr(w)` with a `logic signed [-2:5]`
/// result zero-extended into a signed 32-bit variable. An addition with an
/// unsigned operand (`z + 16'h0`) is unsigned and zero-extends. The values
/// match Icarus Verilog 13.0 and Verilator 5.046.
#[test]
fn signed_offset_range_variables_of_inlined_functions_sign_extend() {
    let text = run(
        r#"
function automatic logic [15:0] fz(logic signed [-2:5] z);
  return z;
endfunction
function automatic logic fl(logic signed [8:1] z);
  return z < 0;
endfunction
function automatic logic [15:0] ft(logic [7:0] w);
  logic signed [-2:5] t;
  t = w;
  return t;
endfunction
function automatic logic [15:0] fu(logic [7:0] w);
  logic signed [1:8] t = w;
  return t;
endfunction
function automatic logic signed [-2:5] fr(logic [7:0] w);
  return w;
endfunction
function automatic logic signed [3:10] fs(logic [7:0] w);
  fs = w;
endfunction
function automatic logic [15:0] fa(logic signed [0:7] z);
  return z + 16'h0;
endfunction
module top;
  logic [7:0] w = 8'hfe;
  logic [0:7] q [0:1];
  logic [15:0] o1, o4, o5, o8;
  logic o2;
  logic signed [31:0] o6, o7;
  wire [15:0] o3 = ft(w);
  wire [15:0] o9 = fz(q[0]);
  wire signed [31:0] o10 = fr(q[1]);
  always_comb o1 = fz(w);
  always_comb o2 = fl(w);
  always_comb o4 = fu(w);
  always_comb o5 = fa(w);
  always_comb o6 = fr(w);
  always_comb o7 = fs(w);
  always_comb o8 = fz(q[1]) + fr(q[0]);
  initial begin
    q[0] = 8'hfe; q[1] = 8'h7e;
    #1 $display("s1 %h %b %h %h %h %h %h %h %h %h", o1, o2, o3, o4, o5, o6, o7, o8, o9, o10);
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    let want = "s1 fffe 1 fffe fffe 00fe fffffffe fffffffe 017c fffe 0000007e";
    assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    assert_eq!(entry_hist(&text, "contassign_ast"), 0, "{text}");
}

/// §7.4.1, §13.4.1: a function that selects a formal, local or result
/// declared with a range other than `[N-1:0]` is not inlined
/// (`selects_offset_range_var`), and a select in the value of a `return`
/// counts. The scan stopped at `return`, so `return z[0]` of
/// `logic [0:7] z` was inlined as bit 0 of `z`, `return z[k +: 4]` of
/// `logic [8:1] z` read the bits one place up, and `return z[6 -: 1]` of
/// `logic signed [-2:5] z` read bit 6 instead of x. Element-select
/// arguments, which now compile, reached those inlined bodies too. The
/// values match Icarus Verilog 13.0.
#[test]
fn selects_in_returned_values_keep_the_interpreter() {
    let text = run(
        r#"
function automatic logic [31:0] f6(logic [0:7] z);
  return z[0];
endfunction
function automatic logic signed [31:0] f4(logic signed [-2:5] z);
  return z[6 -: 1];
endfunction
function automatic logic [3:0] f7(logic [8:1] z, logic [2:0] k);
  if (k == 0) return 4'h5;
  return z[k +: 4];
endfunction
function automatic logic signed [31:0] f2(logic [3:10] y, logic signed [-2:5] z, logic [6:0] u);
  return ($unsigned(y[7 -: 5]) * {z[6 -: 1], y[u]});
endfunction
module top;
  logic [7:0] w = 8'h8e;
  logic [0:2] v4 = 3'b0;
  logic [2:0] k = 3'd1;
  logic [6:0] u = 7'd4;
  int j = 5;
  logic [0:7] r [0:1];
  logic [1:2] v5 [0:3];
  wire [6:0] o1 = f6(w);
  wire [6:0] o2 = f4(v4[k]);
  wire [3:0] o3 = f7(w, k);
  wire [3:0] o4 = f7(w, 3'd0);
  wire [6:0] o5 = f6(r[1]);
  wire [6:0] o6 = f2((v4[1] & v5[j][1:2]), v4[k], u);
  logic [6:0] p1, p2;
  always_comb begin p1 = f6(r[0]); p2 = f4(r[1][k]); end
  initial begin
    r[0] = 8'h7f; r[1] = 8'h80; v5[0] = 2'd1; v5[1] = 2'd2; v5[2] = 2'd0; v5[3] = 2'd3;
    #1 $display("rt %h %h %h %h %h %h %h %h", o1, o2, o3, o4, o5, o6, p1, p2);
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    let want = "rt 01 0X e 5 01 xx 00 0X";
    assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
}

/// §7.4.1: a `return` of a member of an element of a formal with an ascending
/// or offset range (`return a[i].s`) still inlines, with the label mapped; a
/// select of the element itself (`f5`) and of a local's element (`f2`) keep
/// the interpreter. The in-range rows match Verilator 5.054.
#[test]
fn members_of_elements_in_returned_values_still_inline() {
    let text = run(
        r#"
typedef struct packed { logic signed [3:0] s; logic [0:3] m; } e_t;
function automatic logic signed [7:0] f1(e_t [0:3] a, int i); return a[i].s; endfunction
function automatic logic signed [7:0] f2(e_t [0:3] a, int i); e_t [0:3] l; l = a; return l[i].s; endfunction
function automatic logic f3(e_t [0:3] a, int i); return a[i].m[1]; endfunction
function automatic logic [1:0] f4(e_t [5:2] a, int i); return a[i].m[0:1]; endfunction
function automatic logic [3:0] f5(e_t [0:3] a, int i); return a[i][7:4]; endfunction
function automatic logic f6(e_t [0:3] a, int i, int j); return a[i].m[j]; endfunction
module top;
  logic clk = 0; e_t [0:3] v = 32'h192ab47c; int i = 2, k = 3, j = 1;
  logic signed [7:0] o1, o2; logic o3, o6; logic [1:0] o4; logic [3:0] o5;
  always @(posedge clk) o1 <= f1(v, i);
  always @(posedge clk) o2 <= f2(v, i);
  always @(posedge clk) o3 <= f3(v, i);
  always @(posedge clk) o4 <= f4(v, k);
  always @(posedge clk) o5 <= f5(v, i);
  always @(posedge clk) o6 <= f6(v, i, j);
  initial begin
    #1 clk = 1; #1 $display("M %h %h %b %b %h %b", o1, o2, o3, o4, o5, o6);
    clk = 0; i = 4; k = 6;
    #1 clk = 1; #1 $display("M %h %h %b %b %h %b", o1, o2, o3, o4, o5, o6);
    clk = 0; i = 3; k = 2; j = 7;
    #1 clk = 1; #1 $display("M %h %h %b %b %h %b", o1, o2, o3, o4, o5, o6);
    $finish;
  end
endmodule
"#,
        ("XEZIM_FALLBACK_SITES", "1"),
    );
    for w in ["M fb fb 1 01 b 1", "M xx xx x xx x x", "M 07 07 1 11 7 x"] {
        assert!(text.lines().any(|l| l == w), "missing {w:?}:\n{text}");
    }
    let calls = text.matches("reason=Expr_Call_impure").count();
    assert_eq!(calls, 2, "{text}");
}

/// §11.5.1: a signed run-time index keeps its sign, so a negative one
/// names no bit and reads x. On a vector declared `[N-1:0]` a narrow signed
/// index was taken unsigned: `v3[s]` with a 6-bit `s` of -29 read bit 35,
/// and `d[t]` with a 3-bit `t` of -1 read `d[7]`, on elements too. The
/// values match Icarus Verilog 13.0.
#[test]
fn narrow_signed_bit_select_indices_keep_their_sign() {
    let text = run(
        r#"
module top;
  logic [39:0] v3 = 40'h5c49bf2423;
  logic [7:0] d = 8'hff;
  logic [7:0] q [0:1];
  logic [0:7] r [0:1];
  logic signed [5:0] s = -6'sd29;
  logic signed [2:0] t = -3'sd1;
  logic signed [2:0] t3 = 3'sd3;
  wire w1 = v3[s];
  wire w2 = d[t];
  wire w3 = d[t3];
  wire w4 = q[1][t];
  wire w5 = r[1][t];
  wire [39:0] w6 = v3[s] + 3'd5;
  logic p1, p2;
  always_comb begin p1 = v3[s]; p2 = q[0][t]; end
  initial begin
    q[0] = '1; q[1] = '1; r[0] = '1; r[1] = '1;
    #1 $display("sx %b %b %b %b %b %h %b %b", w1, w2, w3, w4, w5, w6, p1, p2);
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    let want = "sx x x 1 x x xxxxxxxxxx x x";
    assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    assert_eq!(entry_hist(&text, "contassign_ast"), 0, "{text}");
}

/// §11.8.1: a bit-select of an element of an unpacked array is unsigned
/// whatever the element's sign, so an operation with it is unsigned and
/// zero-extends the element: `w2[j] + w2[j][3]` of
/// `logic signed [15:0] w2 [0:3]` in a 40-bit context. The element kept its
/// sign and was sign-extended. The values match Icarus Verilog 13.0 and
/// Verilator 5.046.
#[test]
fn bit_selects_of_signed_elements_are_unsigned_operands() {
    let text = run(
        r#"
module top;
  logic signed [15:0] w2 [0:3];
  logic signed [0:15] v2 [0:3];
  int j = 1;
  logic [2:0] k = 3'd7;
  logic [39:0] o1, o2, o3, o4;
  wire [39:0] o5 = w2[j] + w2[j][3];
  always_comb begin
    o1 = w2[j] + w2[j][k - 3'd2];
    o2 = v2[j] + v2[j][k - 3'd2];
    o3 = v2[j] + v2[j][3];
    o4 = w2[j] - w2[j][15];
  end
  initial begin
    w2[1] = 16'h87cd; v2[1] = 16'h87cd;
    #1 $display("se %h %h %h %h %h", o1, o2, o3, o4, o5);
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    let want = "se 00000087cd 00000087ce 00000087cd 00000087cc 00000087ce";
    assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
}

/// §11.5.1: a continuous assignment of one bit selected by a constant
/// index is a one-bit copy, also when the index is a signed literal or a
/// genvar that is not negative: a plain `5`, `3'sd2` and `32'sd6` are
/// signed. Taking only unsigned literals left such copies as compiled
/// assignments. The values match Icarus Verilog 13.0.
#[test]
fn signed_literal_and_genvar_bit_selects_stay_one_bit_copies() {
    let text = run(
        r#"
module top;
  logic [0:7] d = 8'b1011_0010;
  logic [7:0] e = 8'b1011_0010;
  wire r1 = d[5];
  wire r2 = d[3'sd2];
  wire r3 = e[32'sd6];
  wire [3:0] g;
  for (genvar i = 0; i < 4; i++) begin : u
    assign g[i] = e[i];
  end
  initial begin
    #1 $display("T| %b %b %b %b", r1, r2, r3, g);
    d = ~d; e = ~e;
    #1 $display("T| %b %b %b %b", r1, r2, r3, g);
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    for want in ["T| 0 1 0 0010", "T| 1 0 1 1101"] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
    assert_eq!(entry_hist(&text, "gate"), 7, "{text}");
}

/// §11.5.1, §31.3: a literal index wider than 32 bits still names its bit
/// when its value fits, so a timing check on `b[33'd3]` or `b[64'd2]` runs.
/// Reading only literals of 32 bits or fewer skipped such a check.
#[test]
fn wide_literal_bit_selects_name_timing_check_terminals() {
    let text = run(
        r#"
module chk(input [3:0] b);
  reg n = 0; int hits = 0;
  specify $setup(b[64'd2], posedge b[33'd3], 5, n); endspecify
  always @(n) if ($time > 0) hits++;
endmodule
module top;
  logic [3:0] b = 0; chk c(b);
  initial begin
    #10 b[2] = 1; #2 b[3] = 1; #1 $display("S %0d", c.hits); $finish;
  end
endmodule
"#,
        ("XEZIM_JIT", "0"),
    );
    assert!(!text.contains("check skipped"), "{text}");
    assert!(text.lines().any(|l| l == "S 1"), "{text}");
}

/// §11.5.1: a bit-select whose index has an x or z bit names no bit and
/// reads x, whether the x comes from a literal or a parameter and however
/// the index combines it; a store through one writes nothing. Folded in 64
/// bits, such an index read bit 0. The values match Icarus Verilog 13.0.
#[test]
fn x_and_z_constant_indices_read_x() {
    let text = run(
        r#"
module top;
  localparam logic [3:0] PX = 4'bx;
  localparam logic [3:0] PZ = 4'b1z;
  logic [7:0] d = 8'b1010_0111;
  logic [0:7] a = 8'b1010_0111;
  wire r1 = d[PX];
  wire r2 = d[4'bx];
  wire r3 = d[2'bz1];
  wire r4 = a[PZ];
  wire r5 = d[PX + 4'd1];
  wire r6 = d[-PX];
  logic p1, p2, p3;
  logic [7:0] q1, q2;
  logic [0:7] q3;
  always_comb begin
    p1 = d[PX]; p2 = a[4'bx]; p3 = d[PX + 4'd1];
    q1 = d; q1[PX] = 1'b0;
    q2 = d; q2[4'bz] = 1'b0; q2[PX - 1] = 1'b0;
    q3 = a; q3[PZ] = 1'b0;
  end
  initial #1 $display("xi %b %b %b %b %b %b | %b %b %b | %b %b %b", r1, r2, r3, r4, r5, r6, p1, p2, p3, q1, q2, q3);
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    let want = "xi x x x x x x | x x x | 10100111 10100111 10100111";
    assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    assert_eq!(entry_hist(&text, "contassign_ast"), 0, "{text}");
}

/// §11.5.1: an index with an x bit reads x also when the x comes from a
/// package parameter (`pk::PX`) or a member of a structure parameter
/// (`SP.a`); folded as 0, each read bit 0. Concatenations and replications
/// with x bits read x as well. The values match Icarus Verilog 13.0, except
/// those through `SP`, whose members it does not take; they follow §11.5.1.
#[test]
fn package_and_member_parameters_with_x_bits_read_x() {
    let text = run(
        r#"
package pk;
  localparam logic [3:0] PX = 4'b0x10;
  localparam logic [2:0] P2 = 3'd2;
endpackage
module top;
  typedef struct packed { logic [2:0] a; logic [2:0] b; } s_t;
  localparam s_t SP = {3'bx01, 3'd3};
  logic [7:0] d = 8'b1010_0111;
  logic [0:7] a = 8'b1010_0111;
  wire r1 = d[pk::PX];
  wire r2 = d[SP.a];
  wire r3 = d[{1'b0, 2'bx1}];
  wire r4 = d[{2{1'bx}}];
  wire r5 = a[pk::PX + 4'd1];
  wire r6 = d[SP.b];
  wire r7 = d[pk::P2];
  wire r8 = d[{1'b0, 2'b11}];
  logic p1, p2, p3, p4;
  always_comb begin p1 = d[pk::PX]; p2 = d[SP.a]; p3 = d[{1'b0, 2'bx1}]; p4 = a[{2{1'bz}}]; end
  initial #1 $display("xj %b %b %b %b %b %b %b %b | %b %b %b %b", r1, r2, r3, r4, r5, r6, r7, r8, p1, p2, p3, p4);
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    let want = "xj x x x x x 0 1 0 | x x x x";
    assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    assert_eq!(entry_hist(&text, "contassign_ast"), 0, "{text}");
}

/// §11.5.1: a run-time index outside its own packed dimension selects no
/// element and reads x, and a signed index keeps its sign. The compiled
/// offset summed the indices unchecked, so `pv[1][i]` with `i` -3 read a
/// bit of `pv[0]`, and took a narrow signed index unsigned, so `pv[1][s3]`
/// with a 3-bit `s3` of -1 read bit 7. This held for chained selects of
/// descending, ascending, offset and three-dimensional packed vectors, for
/// packed selects of unpacked array elements, for members of packed
/// structures, and for a middle dimension (`p3[1][s3]`). Each `T` line
/// matches the `I` line the procedural code prints, by the interpreter;
/// the in-range values match Verilator 5.046.
#[test]
fn packed_element_indices_outside_their_dimension_read_x() {
    let text = run(
        r#"
module top;
  logic signed [2:0] s3; logic signed [5:0] s; logic [2:0] u3; logic [1:0] u2; int k, i;
  logic [3:0][7:0] pv; logic [0:3][0:7] pa; logic [5:2][9:2] po; logic [3:0][1:0][7:0] p3;
  logic [3:0][7:0] um [2]; logic [0:3][0:7] ua [2];
  typedef struct packed { logic [1:0][7:0] a; logic [7:0] b; } st_t; st_t st;
  wire c01 = pv[1][s3];
  wire c02 = pv[k][s3];
  wire c03 = pv[1][s];
  wire c04 = pv[1][i];
  wire c05 = pa[1][s3];
  wire c06 = pa[k][s3];
  wire c07 = pa[1][i];
  wire c08 = p3[1][1][s3];
  wire c09 = p3[1][k][s];
  wire c10 = um[1][1][s3];
  wire c11 = um[k][1][i];
  wire c12 = st.a[1][s3];
  wire c13 = st.b[s3];
  wire c14 = pv[1][u3];
  wire c15 = po[i][s3 + 4];
  wire c16 = po[3][i];
  wire c17 = ua[1][1][s3];
  wire c18 = pv[s3][1];
  wire c19 = pv[u2][u3];
  wire c20 = p3[s3][1][1];
  wire [7:0] e1 = pv[s3];
  wire [7:0] e2 = pa[s3];
  wire [7:0] e3 = um[1][s3];
  wire [15:0] e4 = p3[s3];
  wire [7:0] e5 = st.a[s3];
  wire [7:0] e6 = p3[1][s3];
  wire [7:0] e7 = po[i];
  initial begin
    pv = 32'h5a3c_cdef; pa = 32'h12cd_ef34; po = 32'h9876_5432; p3 = 64'h1234_5678_cdef_ffff; um[1] = pv; um[0] = ~pv; ua[1] = pa; ua[0] = ~pa;
    st = 24'hcdefff; k = 1;
    for (int j = -4; j < 4; j++) begin
      s3 = j; s = j; i = j; u3 = j; u2 = j;
      #1 $display("T %0d %b%b%b%b%b%b%b%b%b%b %b%b%b%b%b%b%b%b%b%b %h %h %h %h %h %h %h", j, c01, c02, c03, c04, c05, c06, c07, c08, c09, c10,
        c11, c12, c13, c14, c15, c16, c17, c18, c19, c20, e1, e2, e3, e4, e5, e6, e7);
      $display("I %0d %b%b%b%b%b%b%b%b%b%b %b%b%b%b%b%b%b%b%b%b %h %h %h %h %h %h %h", j,
        pv[1][s3], pv[k][s3], pv[1][s], pv[1][i], pa[1][s3], pa[k][s3], pa[1][i], p3[1][1][s3], p3[1][k][s], um[1][1][s3],
        um[k][1][i], st.a[1][s3], st.b[s3], pv[1][u3], po[i][s3 + 4], po[3][i], ua[1][1][s3], pv[s3][1], pv[u2][u3], p3[s3][1][1],
        pv[s3], pa[s3], um[1][s3], p3[s3], st.a[s3], p3[1][s3], po[i]);
    end
    $finish;
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    for want in [
        "T -4 xxxxxxxxxx xxx0xxxx0x xx xx xx xxxx xx xx xx",
        "T -3 xxxxxxxxxx xxx0xxxx0x xx xx xx xxxx xx xx xx",
        "T -2 xxxxxxxxxx xxx1xxxx0x xx xx xx xxxx xx xx xx",
        "T -1 xxxxxxxxxx xxx1xxxx0x xx xx xx xxxx xx xx xx",
        "T 0 1111111111 1111xx1111 ef 12 ef ffff ef ef xx",
        "T 1 0000111000 0010xx1000 cd cd cd cdef cd cd xx",
        "T 2 1111000111 1111100011 3c ef 3c 5678 xx xx 32",
        "T 3 1111000111 1111000111 5a 34 5a 1234 xx xx 54",
    ] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
        let interp = format!("I{}", &want[1..]);
        assert!(
            text.lines().any(|l| l == interp),
            "missing {interp:?}:\n{text}"
        );
    }
    assert_eq!(entry_hist(&text, "contassign_ast"), 0, "{text}");
}

/// §11.5.1: a block that also selects from an ascending array element
/// compiles, and so reads packed elements through the compiled offset; an
/// index outside its dimension there reads x as well (`pv[1][s3]` with
/// `s3` -1, `pv[1][i]` with `i` -3).
#[test]
fn compiled_blocks_with_element_selects_read_x_outside_a_dimension() {
    let text = run(
        r#"
module top;
  logic signed [2:0] s3; int i; logic [1:0] ix; logic [2:0] k; logic [3:0][7:0] pv; logic [0:7] qa [4]; logic [1:0] a, b, c;
  always_comb begin a = {pv[1][s3], qa[ix][k]}; end
  always_comb begin b = {pv[1][i], qa[ix][k]}; end
  always_comb begin c = {pv[1][s3], pv[1][i]}; end
  initial begin pv = 32'h0000_cdef; foreach (qa[j]) qa[j] = 8'h96 + j; ix = 1; k = 3; s3 = -1; i = -3; #1 $display("T %b %b %b", a, b, c); s3 = 2; i = 2; #1 $display("T %b %b %b", a, b, c); $finish; end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    for want in ["T x1 x1 xx", "T 11 11 11"] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
    }
    assert!(entry_hist(&text, "alwaysblk_c") > 0, "{text}");
}

/// §11.5.1: one run-time index of a packed vector selects a whole element,
/// and the same rules hold there: a signed index keeps its sign and one
/// outside the dimension reads x or writes nothing. With a 3-bit `s` of -4,
/// `pv[s]` on `[4:1]` read element 4 and `wb[s] = '1` and `wn[s] <= '1`
/// wrote it; with `s` -1, `pn[s]` on `[-1:-2]` and the struct member
/// `st.m[s]` on `[1:-2]` read x. Each `E` line's selects match the `F` line
/// the procedural code prints, by the interpreter; the in-range values
/// match Verilator 5.046.
#[test]
fn packed_element_selects_and_stores_keep_a_signed_index() {
    let text = run(
        r#"
module top;
  logic clk = 0; logic signed [2:0] s3; int i;
  logic [4:1][3:0] pv; logic [-1:-2][3:0] pn; logic [1:4][3:0] pa;
  typedef struct packed { logic [1:0] h; logic [1:-2][1:0] m; } t_t; t_t st;
  logic [4:1][3:0] wb, wn; logic [1:4][3:0] wa;
  wire [3:0] c1 = pv[s3];
  wire [3:0] c2 = pn[s3];
  wire [3:0] c3 = pa[s3];
  wire [1:0] c4 = st.m[s3];
  wire [3:0] c5 = pv[i];
  always @(posedge clk) begin
    wb = 0; wb[s3] = '1;
    wn <= 0; wn[s3] <= '1;
    wa = 0; wa[i] = '1;
  end
  initial begin
    pv = 16'h4321; pn = 8'h65; pa = 16'h89ab; st = 10'h2e4;
    for (int j = -4; j < 4; j++) begin
      s3 = j; i = j;
      #1 clk = 1; #1 clk = 0;
      #1 $display("E %0d %h %h %h %b %h %h %h %h", j, c1, c2, c3, c4, c5, wb, wn, wa);
      $display("F %0d %h %h %h %b %h", j, pv[s3], pn[s3], pa[s3], st.m[s3], pv[i]);
    end
    $finish;
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    for want in [
        "E -4 x x x xx x 0000 0000 0000",
        "E -3 x x x xx x 0000 0000 0000",
        "E -2 x 5 x 00 x 0000 0000 0000",
        "E -1 x 6 x 01 x 0000 0000 0000",
        "E 0 x x x 10 x 0000 0000 0000",
        "E 1 1 x 8 11 1 000f 000f f000",
        "E 2 2 x 9 xx 2 00f0 00f0 0f00",
        "E 3 3 x a xx 3 0f00 0f00 00f0",
    ] {
        assert!(text.lines().any(|l| l == want), "missing {want:?}:\n{text}");
        let fields: Vec<&str> = want.split(' ').take(7).collect();
        let interp = format!("F {}", fields[1..].join(" "));
        assert!(
            text.lines().any(|l| l == interp),
            "missing {interp:?}:\n{text}"
        );
    }
    assert_eq!(entry_hist(&text, "contassign_ast"), 0, "{text}");
}

/// §11.5.1: the offset of an index outside its packed dimension is one past
/// the vector, not an x constant, so a block that reads packed elements
/// through `int` loop indices still runs on the two-state path, which bails
/// at run time only when such an index occurs. With an x constant every
/// evaluation of the block ran four-state. The sum matches Verilator 5.046.
#[test]
fn checked_packed_element_indices_keep_the_two_state_path() {
    let text = run(
        r#"
module top; parameter N = 1000;
  logic clk = 0; logic [7:0][7:0] pv; logic [0:7][7:0] pa; logic [15:0] acc; logic [2:0] u;
  always @(posedge clk) begin
    for (int j = 0; j < 8; j++)
      for (int k = 0; k < 8; k++) acc = acc + pv[j][k] + pa[k][j];
    for (int j = 0; j < 8; j++) begin u = j; acc = acc ^ pv[u][u] ^ pv[u]; end
    pv = {pv[6:0], pv[7] ^ acc[7:0]};
  end
  initial begin
    pv = 64'h0123456789abcdef; pa = 64'hfedcba9876543210; acc = 0;
    repeat (N) begin #1 clk = 1; #1 clk = 0; end
    $display("acc %h", acc); $finish;
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    assert!(text.lines().any(|l| l == "acc c597"), "{text}");
    let evals = text
        .lines()
        .find_map(|l| l.strip_prefix("[PROF] two_state_evals="))
        .and_then(|v| v.split(' ').next())
        .and_then(|v| v.parse::<u64>().ok());
    assert_eq!(evals, Some(1000), "{text}");
}

/// §11.5.1: a constant-count loop's index needs no check where the loop
/// stays inside the dimension (`pv[j][k]` for `j` 0 to 3 on `[3:0]`), and
/// gets one where it does not: `pv[j][1]` for `j` 4 and 5 and `pv[1][j]`
/// for `j` -2 and -1 read x. The in-range bits match Verilator 5.046.
#[test]
fn loop_indices_of_packed_elements_are_checked_only_past_the_dimension() {
    let text = run(
        r#"
module top;
  logic [3:0][7:0] pv; logic [7:0] a, b, c;
  always_comb begin
    a = 0;
    for (int j = 0; j < 4; j++)
      for (int k = 0; k < 8; k++) a[k] = a[k] ^ pv[j][k];
    b = 0;
    for (int j = 0; j < 6; j++) b[j] = pv[j][1];
    c = 0;
    for (int j = -2; j < 2; j++) c[j + 2] = pv[1][j];
  end
  initial begin
    pv = 32'h5a3c_cdef;
    #1 $display("L %b %b %b", a, b, c);
  end
endmodule
"#,
        ("XEZIM_PROFILE_TIMING", "1"),
    );
    assert!(
        text.lines().any(|l| l == "L 01000100 00xx1001 000001xx"),
        "{text}"
    );
    assert!(entry_hist(&text, "alwaysblk_c") > 0, "{text}");
}
