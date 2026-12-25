//! An x or z constant that only a skippable path reads, such as the `'x`
//! default arm of a `casez` multiplexer (§12.5.1), no longer keeps a block
//! off the two-state executor. Reaching the constant before anything is
//! stored hands the evaluation back to the four-state VM, which computes the
//! x (§5.7.1, §11.4.11). These tests pin both halves: the blocks run
//! two-state, and every value, x and z included, matches the run with
//! two-state islands off and the output of Icarus Verilog 13.0.

use std::process::Command;

fn run(src: &str, two_state: bool) -> String {
    // Unique per call: these tests run as parallel threads of one process.
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_tsxabort_{}_{}_{}",
        u8::from(two_state),
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tb.sv");
    std::fs::write(&path, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args([
        "--simulate",
        "-s",
        "tb_shape",
        path.to_str().unwrap(),
        "--no-cache",
    ])
    .env("XEZIM_PROFILE_TIMING", "1");
    // The counters below are the two-state executor's; native code would
    // take the same blocks and leave them at zero.
    cmd.env_remove("XEZIM_JIT");
    cmd.env_remove("XEZIM_AOT");
    if !two_state {
        cmd.env("XEZIM_TWO_STATE", "0");
    }
    let out = cmd.output().expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_dir_all(&dir);
    text
}

/// The number after `key` in the profile lines, 0 when absent.
fn stat(text: &str, key: &str) -> u64 {
    text.split(key)
        .nth(1)
        .and_then(|t| t.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// `(N entries lowered)` from the two-state profile line.
fn lowered(text: &str) -> u64 {
    text.split("two_state_evals=")
        .nth(1)
        .and_then(|t| t.split('(').nth(1))
        .and_then(|t| t.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn lines<'a>(text: &'a str, prefix: &str) -> Vec<&'a str> {
    text.lines().filter(|l| l.starts_with(prefix)).collect()
}

/// One-hot `casez` multiplexers whose default arm is `'x`, `N'bz`,
/// `{N{1'bx}}` or `N'bx`, 44 and 128 bits wide; two see only the default
/// arm for the first cycles (a reset), one sees it in every evaluation.
const ENGAGE: &str = r#"module tb_shape;
  reg clk = 0; always #5 clk = ~clk;
  integer cyc = 0;
  reg [31:0] lfsr = 32'hACE1_1234;
  wire [3:0] sel = 4'b0001 << lfsr[1:0];
  wire [3:0] sel_rst = (cyc < 8) ? 4'b0000 : sel;
  function [43:0] mux44(input [43:0] a, input [175:0] b, input [3:0] s);
    (* parallel_case *) casez (s)
      4'b???1: mux44 = b[43:0];
      4'b??1?: mux44 = b[87:44];
      4'b?1??: mux44 = b[131:88];
      4'b1???: mux44 = b[175:132];
      default: mux44 = a;
    endcase
  endfunction
  function [127:0] mux128(input [127:0] a, input [511:0] b, input [3:0] s);
    (* parallel_case *) casez (s)
      4'b???1: mux128 = b[127:0];
      4'b??1?: mux128 = b[255:128];
      4'b?1??: mux128 = b[383:256];
      4'b1???: mux128 = b[511:384];
      default: mux128 = a;
    endcase
  endfunction
  wire [43:0] d0 = {lfsr[11:0], lfsr}, d1 = ~d0, d2 = d0 ^ 44'h5a5_5a5a_5a5a, d3 = {d0[21:0], d0[43:22]};
  wire [127:0] w0 = {4{lfsr}}, w1 = ~w0, w2 = {w0[63:0], ~w0[63:0]}, w3 = w0 ^ {4{32'h0f0f_f0f0}};
  wire [43:0] yx = mux44('x, {d3, d2, d1, d0}, sel);
  wire [43:0] yz = mux44(44'bz, {d3, d2, d1, d0}, sel);
  wire [43:0] yr = mux44('x, {d3, d2, d1, d0}, sel_rst);
  wire [43:0] yn = mux44('x, {d3, d2, d1, d0}, sel & {4{cyc[31]}});
  wire [127:0] wx = mux128('x, {w3, w2, w1, w0}, sel);
  wire [127:0] wf = mux128({128{1'bx}}, {w3, w2, w1, w0}, sel);
  wire [127:0] wr = mux128(128'bx, {w3, w2, w1, w0}, sel_rst);
  reg [127:0] csum = 0;
  always @(posedge clk) begin
    lfsr <= {lfsr[30:0], lfsr[31] ^ lfsr[21] ^ lfsr[1] ^ lfsr[0]};
    if (cyc >= 8) csum <= {csum[126:0], csum[127]} ^ {yx, yz, yr} ^ wx ^ wf ^ wr;
    cyc <= cyc + 1;
    if (cyc == 400) begin $display("CSUM=%h N=%h", csum, yn); $finish; end
  end
endmodule
"#;

#[test]
fn x_default_multiplexers_run_two_state() {
    let on = run(ENGAGE, true);
    let off = run(ENGAGE, false);
    let want = "CSUM=5701a16b07d8547baeb15161d02d8b5c N=xxxxxxxxxxx";
    assert_eq!(lines(&on, "CSUM="), [want], "two-state run:\n{on}");
    assert_eq!(lines(&off, "CSUM="), [want], "four-state run:\n{off}");
    // The seven multiplexers lower; before, each x or z default kept its
    // block on the VM.
    assert!(lowered(&on) >= 16, "multiplexers did not lower:\n{on}");
    // Most evaluations finish two-state: the entries that saw x during
    // reset came back afterwards.
    let evals = stat(&on, "two_state_evals=");
    assert!(evals >= 5500, "two-state evaluations {evals}:\n{on}");
    // The entry that always takes the default arm aborts, then sleeps:
    // a few dozen aborts over 400 cycles, not one per evaluation.
    let aborts = stat(&on, "run_abort=");
    assert!(aborts > 0 && aborts <= 64, "aborts {aborts}:\n{on}");
}

/// x and z defaults with one-hot, zero, two-hot, x and z selectors; an x in
/// the selected and in an unselected input; an `if` whose condition is x or
/// z (§12.4: the else arm, here the x); a store before the x use; and a
/// block that waits, where the abort is not admitted.
const VALUES: &str = r#"module tb_shape;
  reg clk = 0; always #5 clk = ~clk;
  reg [31:0] cnt = 0;
  reg [3:0] sel = 4'b0001;
  reg c = 1'b1;
  localparam [43:0] P1 = 44'hfed_cba9_8765, P1X = 44'hfed_cba9_87x5;
  reg [43:0] p0 = 44'h123_4567_89ab, p1 = P1, p2 = 44'h0f0_f0f0_f0f0, p3 = 44'h5a5_a5a5_a5a5;
  reg [127:0] w0 = {4{32'h1111_2222}}, w1 = {4{32'h3333_4444}}, w2 = {4{32'h5555_6666}};
  // §12.5.1, §5.7.1: a casez one-hot multiplexer whose default arm takes an x or z argument.
  function [43:0] mux44(input [43:0] a, input [175:0] b, input [3:0] s);
    (* parallel_case *) casez (s)
      4'b???1: mux44 = b[43:0];
      4'b??1?: mux44 = b[87:44];
      4'b?1??: mux44 = b[131:88];
      4'b1???: mux44 = b[175:132];
      default: mux44 = a;
    endcase
  endfunction
  function [127:0] mux128(input [127:0] a, input [383:0] b, input [2:0] s);
    (* parallel_case *) casez (s)
      3'b??1: mux128 = b[127:0];
      3'b?1?: mux128 = b[255:128];
      3'b1??: mux128 = b[383:256];
      default: mux128 = a;
    endcase
  endfunction
  // §12.4: an x default reached through if/else inside a function.
  function [31:0] pick(input c, input [31:0] a);
    if (c) pick = a; else pick = 'x;
  endfunction
  wire [43:0] yx = mux44(44'hx, {p3, p2, p1, p0}, sel);
  wire [43:0] yz = mux44('z, {p3, p2, p1, p0}, sel);
  wire [127:0] wx = mux128('x, {w2, w1, w0}, sel[2:0]);
  wire [127:0] wz = mux128(128'bz, {w2, w1, w0}, sel[2:0]);
  wire [127:0] wf = mux128({128{1'bx}}, {w2, w1, w0}, sel[2:0]);
  wire [31:0] pk = pick(c, p0[31:0]);
  // A store before the x use: the block stays on the four-state path.
  reg [3:0] early; reg [43:0] late;
  always_comb begin
    early = sel;
    late = mux44(44'hx, {p3, p2, p1, p0}, early);
  end
  // A block that waits: the abort is not admitted there.
  reg [43:0] dly;
  always begin
    @(posedge clk);
    #1 dly = sel[0] ? p0 : 44'hx;
  end
  always @(posedge clk) begin
    cnt <= cnt + 1;
    case (cnt % 12)
      0: begin sel <= 4'b0001; c <= 1'b1; end
      1: sel <= 4'b0010;
      2: sel <= 4'b0100;
      3: sel <= 4'b1000;
      4: begin sel <= 4'b0000; c <= 1'b0; end            // default arm: x / z
      5: begin sel <= 4'b0110; c <= 1'bx; end            // two-hot: the first match wins
      6: begin sel <= 4'b00x0; c <= 1'b1; end            // x selector bit
      7: begin sel <= 4'b0z00; p1 <= P1X; end  // z selector bit; x in an unselected part
      8: sel <= 4'b0010;                                 // x in the selected part
      9: begin sel <= 4'b0001; p1 <= P1; c <= 1'bz; end
      10: sel <= 4'b0000;
      11: sel <= 4'b1000;
    endcase
  end
  always @(negedge clk)
    if (cnt < 13) $display("V%0d s=%b yx=%h yz=%h wx=%h wz=%h wf=%h pk=%h late=%h dly=%h",
                           cnt, sel, yx, yz, wx, wz, wf, pk, late, dly);
    else if (cnt == 600) $finish;
endmodule
"#;

const VALUES_WANT: &str = "V1 s=0001 yx=123456789ab yz=123456789ab wx=11112222111122221111222211112222 wz=11112222111122221111222211112222 wf=11112222111122221111222211112222 pk=456789ab late=123456789ab dly=123456789ab\n\
V2 s=0010 yx=fedcba98765 yz=fedcba98765 wx=33334444333344443333444433334444 wz=33334444333344443333444433334444 wf=33334444333344443333444433334444 pk=456789ab late=fedcba98765 dly=xxxxxxxxxxx\n\
V3 s=0100 yx=0f0f0f0f0f0 yz=0f0f0f0f0f0 wx=55556666555566665555666655556666 wz=55556666555566665555666655556666 wf=55556666555566665555666655556666 pk=456789ab late=0f0f0f0f0f0 dly=xxxxxxxxxxx\n\
V4 s=1000 yx=5a5a5a5a5a5 yz=5a5a5a5a5a5 wx=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx wz=zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz wf=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx pk=456789ab late=5a5a5a5a5a5 dly=xxxxxxxxxxx\n\
V5 s=0000 yx=xxxxxxxxxxx yz=zzzzzzzzzzz wx=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx wz=zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz wf=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx pk=xxxxxxxx late=xxxxxxxxxxx dly=xxxxxxxxxxx\n\
V6 s=0110 yx=fedcba98765 yz=fedcba98765 wx=33334444333344443333444433334444 wz=33334444333344443333444433334444 wf=33334444333344443333444433334444 pk=xxxxxxxx late=fedcba98765 dly=xxxxxxxxxxx\n\
V7 s=00x0 yx=xxxxxxxxxxx yz=zzzzzzzzzzz wx=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx wz=zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz wf=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx pk=456789ab late=xxxxxxxxxxx dly=xxxxxxxxxxx\n\
V8 s=0z00 yx=0f0f0f0f0f0 yz=0f0f0f0f0f0 wx=55556666555566665555666655556666 wz=55556666555566665555666655556666 wf=55556666555566665555666655556666 pk=456789ab late=0f0f0f0f0f0 dly=xxxxxxxxxxx\n\
V9 s=0010 yx=fedcba987x5 yz=fedcba987x5 wx=33334444333344443333444433334444 wz=33334444333344443333444433334444 wf=33334444333344443333444433334444 pk=456789ab late=fedcba987x5 dly=xxxxxxxxxxx\n\
V10 s=0001 yx=123456789ab yz=123456789ab wx=11112222111122221111222211112222 wz=11112222111122221111222211112222 wf=11112222111122221111222211112222 pk=xxxxxxxx late=123456789ab dly=123456789ab\n\
V11 s=0000 yx=xxxxxxxxxxx yz=zzzzzzzzzzz wx=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx wz=zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz wf=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx pk=xxxxxxxx late=xxxxxxxxxxx dly=xxxxxxxxxxx\n\
V12 s=1000 yx=5a5a5a5a5a5 yz=5a5a5a5a5a5 wx=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx wz=zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz wf=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx pk=xxxxxxxx late=5a5a5a5a5a5 dly=xxxxxxxxxxx";

#[test]
fn x_default_values_match_four_state() {
    let want: Vec<&str> = VALUES_WANT.lines().collect();
    let on = run(VALUES, true);
    let off = run(VALUES, false);
    assert_eq!(lines(&on, "V"), want, "two-state run:\n{on}");
    assert_eq!(lines(&off, "V"), want, "four-state run:\n{off}");
    assert!(stat(&on, "run_abort=") > 0, "no abort taken:\n{on}");
}

/// A loop whose second trip reaches the x arm (§12.7.1): the abort is not
/// admitted in a block with a back edge, since the re-run would repeat the
/// first trip's effects. Each clock prints three lines, as Icarus Verilog
/// 13.0 does; the abort printed a fourth.
const LOOP_DISPLAY: &str = r#"module tb_shape; logic clk=0; integer k=3, n=0; logic [2:0] c=3'b010; logic [3:0] a=4'b0101, y=0;
 always @(posedge clk) for (int i=0;i<k;i++) begin if (c[i]) y = a & 4'b1x0x; $display("T tick"); n = n + 1; end
 initial begin #1 clk=1; #1 $display("T n=%0d y=%b", n, y); clk=0; a=4'b01x1; #1 clk=1; #1 $display("T n=%0d y=%b", n, y); $finish; end
endmodule
"#;

/// The same loop with an x bit in its input, so the x-plane executor runs
/// it, where nothing is saved for undoing: `n` ends at 12 (Icarus Verilog
/// 13.0); the abort left 16.
const LOOP_XPLANE: &str = r#"module tb_shape; logic clk=0; logic [31:0] k=3, n=0; logic [2:0] c=3'b010; logic [3:0] a=4'b01x1; logic [7:0] y=0;
 always @(posedge clk) for (int i=0;i<k;i++) begin if (c[i]) y = {a, 4'b1x0x}; n = n + 1; end
 initial begin repeat (4) begin #1 clk=1; #1 clk=0; end $display("T n=%0d y=%b", n, y); $finish; end
endmodule
"#;

#[test]
fn x_arm_in_a_loop_runs_each_trip_once() {
    let tick = "T tick";
    let want_display = [
        tick,
        tick,
        tick,
        "T n=3 y=0x0x",
        tick,
        tick,
        tick,
        "T n=6 y=0x0x",
    ];
    for two_state in [true, false] {
        let out = run(LOOP_DISPLAY, two_state);
        assert_eq!(
            lines(&out, "T "),
            want_display,
            "two_state={two_state}:\n{out}"
        );
        let out = run(LOOP_XPLANE, two_state);
        assert_eq!(
            lines(&out, "T "),
            ["T n=12 y=01x11x0x"],
            "two_state={two_state}:\n{out}"
        );
    }
}

/// Code coverage of a block whose x arm aborts on the x-plane executor (the
/// input holds an x bit): the always_comb runs 5 times (time 0 and four
/// changes of `a` or `c`, §9.2.2.2) and the `if` arm 3 times. The aborted
/// x-plane run left its counts in place, so the VM counted again: 8 and 6.
const COV: &str = r#"module tb_shape; logic c=0; logic [3:0] a=4'b0101; logic [7:0] b=0, y;
 always_comb begin if (c) y = {a, 4'b1x0x}; else y = b; end
 initial begin #1 a=4'b01x1; #1 c=1; #1 a=4'b11x1; #1 a=4'b10x1; #1 $display("T y=%b", y); $finish; end
endmodule
"#;

/// Every `"count": N` of the coverage database, in file order, after a run
/// with `--code-coverage`.
fn cov_counts(src: &str, two_state: bool) -> (String, Vec<u64>) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_tsxcov_{}_{}_{}",
        u8::from(two_state),
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tb.sv"), src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args([
        "--simulate",
        "-s",
        "tb_shape",
        "tb.sv",
        "--no-cache",
        "--code-coverage",
    ])
    .current_dir(&dir);
    cmd.env_remove("XEZIM_JIT");
    cmd.env_remove("XEZIM_AOT");
    if !two_state {
        cmd.env("XEZIM_TWO_STATE", "0");
    }
    let out = cmd.output().expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    let db = std::fs::read_to_string(dir.join("xezim_cov.json")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let counts = db
        .split("\"count\": ")
        .skip(1)
        .filter_map(|t| t.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok())
        .collect();
    (text, counts)
}

#[test]
fn aborted_x_plane_run_counts_coverage_once() {
    let (on_text, on) = cov_counts(COV, true);
    let (off_text, off) = cov_counts(COV, false);
    assert_eq!(lines(&on_text, "T "), ["T y=10x11x0x"], "{on_text}");
    assert_eq!(lines(&off_text, "T "), ["T y=10x11x0x"], "{off_text}");
    // The always_comb, then its `if` arm, lead the statement list.
    assert_eq!(off.get(..2), Some(&[5, 3][..]), "four-state counts {off:?}");
    assert_eq!(on, off, "two-state counts differ:\n{on_text}");
}
