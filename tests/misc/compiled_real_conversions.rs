//! IEEE 1800-2023 §20.5: `$rtoi`, `$itor`, `$shortrealtobits` and
//! `$bitstoshortreal` compile to `Insn::RealMath` in edge blocks, an inlined
//! function, a process with a wait and a continuous assignment, instead of
//! running each call on the AST interpreter. `$rtoi` truncates toward zero
//! to a signed 32-bit `integer` (0 for NaN, the infinities and values outside
//! the 64-bit range); `int'()` beside it rounds. `$itor` of a real rounds and
//! gives a positive zero.
//!
//! `$bitstoreal` and `$realtobits` on the two-state executor read and write
//! the bit pattern: converting the operand to real first read
//! `64'h3FF0000000000000` as 4.6e18.
//!
//! Every run prints exactly the interpreter's lines (`XEZIM_REAL_MATH_BYTECODE=0`),
//! which are the expected ones: on the two-state executor, the four-state VM
//! and with methods compiled on their first call.

use std::process::Command;

/// Run `src` (top `top`) with `env`; return (stdout, stderr).
fn run(src: &str, env: &[(&str, &str)]) -> (String, String) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_real_conv_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", "--no-cache"])
        .arg(&path);
    for v in [
        "XEZIM_REAL_MATH_BYTECODE",
        "XEZIM_TWO_STATE",
        "XEZIM_METHOD_TIER",
        "XEZIM_FALLBACK_SITES",
    ] {
        cmd.env_remove(v);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "simulation failed:\n{stdout}\n{stderr}"
    );
    (stdout, stderr)
}

/// The `CHECK` lines, in the order they were printed.
fn checks(stdout: &str) -> Vec<&str> {
    stdout.lines().filter(|l| l.starts_with("CHECK ")).collect()
}

const SRC: &str = r#"module top;
  // Operands, set by the initial block before each wake of the blocks below.
  real r;
  int i;
  longint li;
  bit [31:0] b32;
  bit [63:0] b64;
  logic [7:0] lx;
  int k;
  // Results of the compiled edge block.
  integer rt, rt_f, rt_m;
  int rnd;
  real it_i, it_l, it_r;
  bit [31:0] srb;
  real bsr, bsr_l, br, br_i;
  bit [63:0] rb, rb_i;
  // Results of the four-state block, which reads x bits.
  integer rt_x;
  real it_x;
  // A continuous assignment.
  wire integer rt_ca = $rtoi(r * 2.0);

  class C;
    function integer half(real a);
      return $rtoi(a / 2.0);
    endfunction
  endclass
  C c = new;

  function automatic integer trunc_plus1(real a);
    return $rtoi(a) + 1;
  endfunction

  always @(k) begin
    rt = $rtoi(r);
    rt_f = trunc_plus1(r);
    rnd = int'(r);
    it_i = $itor(i);
    it_l = $itor(li);
    it_r = $itor(r);
    srb = $shortrealtobits(r);
    bsr = $bitstoshortreal(b32);
    bsr_l = $bitstoshortreal(li);
  end

  // A class method, compiled on its first call or interpreted.
  always @(k) rt_m = c.half(r);

  // Only the 64-bit conversions, so the block has nothing else that keeps
  // it off the two-state executor.
  always @(k) begin
    rb = $realtobits(r);
    br = $bitstoreal(b64);
    rb_i = $realtobits(i);
    br_i = $bitstoreal(i);
  end

  // A process with a wait: a compiled state machine.
  integer rt_p;
  always begin
    @(k);
    #0 rt_p = $rtoi(r - 1.0);
  end

  always @(k) begin
    rt_x = $rtoi(lx);
    it_x = $itor(lx);
  end

  task automatic show(input string tag);
    $display("CHECK %s rtoi=%0d f=%0d m=%0d ca=%0d int=%0d itor_i=%h itor_l=%h itor_r=%h srb=%h bsr=%h rb=%h br=%h x=%0d itor_x=%h p=%0d bsr_l=%h rb_i=%h br_i=%h",
             tag, rt, rt_f, rt_m, rt_ca, rnd, $realtobits(it_i), $realtobits(it_l), $realtobits(it_r),
             srb, $realtobits(bsr), rb, $realtobits(br), rt_x, $realtobits(it_x), rt_p,
             $realtobits(bsr_l), rb_i, $realtobits(br_i));
  endtask

  task automatic step(input string tag, input real rv, input int iv, input longint lv,
                      input bit [31:0] b32v, input bit [63:0] b64v, input logic [7:0] lxv);
    r = rv; i = iv; li = lv; b32 = b32v; b64 = b64v; lx = lxv;
    k = k + 1;
    #1 show(tag);
  endtask

  initial begin
    k = 0;
    step("pos",     3.7,  5, 64'sd0, 32'h3fc00000, 64'h3FF0000000000000, 8'd3);
    step("neg",    -3.7, -5, -64'sd7, 32'hbdcccccd, 64'hC004000000000000, 8'hff);
    step("half",    0.5,  0, 64'sd1, 32'h7f800000, 64'h8000000000000000, 8'b1x0x_0011);
    step("mhalf",  -0.5, 2147483647, 64'sd4611686018427387905, 32'hff800000, 64'h7FF8000000000001, 8'bz);
    step("2p5",     2.5, -2147483648, -64'sd9223372036854775807, 32'h00000001, 64'h0000000000000001, 8'h80);
    step("m2p5",   -2.5, 1, 64'sd3, 32'h7fc00000, 64'h7FF0000000000000, 8'h7f);
    step("m0p4",   -0.4, 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("mzero",  -0.0, 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("big31",   2147483647.9, 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("2p31",    2.0**31, 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("m2p31m1", -(2.0**31) - 1.0, 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("4e9",     4.0e9, 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("m1e10",  -1.0e10, 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("2p63m",   2.0**63 - 1024.0, 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("2p63",    2.0**63, 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("m2p63",  -(2.0**63), 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("1e300",   1.0e300, 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("1em50",   1.0e-50, 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("big38",   1.0e39, 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("nan",     $bitstoreal(64'h7FF8000000000000), 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("inf",     $bitstoreal(64'h7FF0000000000000), 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    step("minf",    $bitstoreal(64'hFFF0000000000000), 1, 64'sd3, 32'h0, 64'h0, 8'h0);
    $finish;
  end
endmodule
"#;

const EXPECTED: &[&str] = &[
    r#"CHECK pos rtoi=3 f=4 m=1 ca=7 int=4 itor_i=4014000000000000 itor_l=0000000000000000 itor_r=4010000000000000 srb=406ccccd bsr=3ff8000000000000 rb=400d99999999999a br=3ff0000000000000 x=3 itor_x=4008000000000000 p=2 bsr_l=0000000000000000 rb_i=4014000000000000 br_i=0000000000000005"#,
    r#"CHECK neg rtoi=-3 f=-2 m=-1 ca=-7 int=-4 itor_i=c014000000000000 itor_l=c01c000000000000 itor_r=c010000000000000 srb=c06ccccd bsr=bfb99999a0000000 rb=c00d99999999999a br=c004000000000000 x=255 itor_x=406fe00000000000 p=-4 bsr_l=ffffffff20000000 rb_i=c014000000000000 br_i=00000000fffffffb"#,
    r#"CHECK half rtoi=0 f=1 m=0 ca=1 int=1 itor_i=0000000000000000 itor_l=3ff0000000000000 itor_r=3ff0000000000000 srb=3f000000 bsr=7ff0000000000000 rb=3fe0000000000000 br=8000000000000000 x=131 itor_x=4060600000000000 p=0 bsr_l=36a0000000000000 rb_i=0000000000000000 br_i=0000000000000000"#,
    r#"CHECK mhalf rtoi=0 f=1 m=0 ca=-1 int=-1 itor_i=41dfffffffc00000 itor_l=43d0000000000000 itor_r=bff0000000000000 srb=bf000000 bsr=fff0000000000000 rb=bfe0000000000000 br=7ff8000000000001 x=0 itor_x=0000000000000000 p=-1 bsr_l=36a0000000000000 rb_i=41dfffffffc00000 br_i=000000007fffffff"#,
    r#"CHECK 2p5 rtoi=2 f=3 m=1 ca=5 int=3 itor_i=c1e0000000000000 itor_l=c3e0000000000000 itor_r=4008000000000000 srb=40200000 bsr=36a0000000000000 rb=4004000000000000 br=0000000000000001 x=128 itor_x=4060000000000000 p=1 bsr_l=36a0000000000000 rb_i=c1e0000000000000 br_i=0000000080000000"#,
    r#"CHECK m2p5 rtoi=-2 f=-1 m=-1 ca=-5 int=-3 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=c008000000000000 srb=c0200000 bsr=7ff8000000000000 rb=c004000000000000 br=7ff0000000000000 x=127 itor_x=405fc00000000000 p=-3 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK m0p4 rtoi=0 f=1 m=0 ca=0 int=0 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=0000000000000000 srb=becccccd bsr=0000000000000000 rb=bfd999999999999a br=0000000000000000 x=0 itor_x=0000000000000000 p=-1 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK mzero rtoi=0 f=1 m=0 ca=0 int=0 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=0000000000000000 srb=80000000 bsr=0000000000000000 rb=8000000000000000 br=0000000000000000 x=0 itor_x=0000000000000000 p=-1 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK big31 rtoi=2147483647 f=-2147483648 m=1073741823 ca=-1 int=-2147483648 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=41e0000000000000 srb=4f000000 bsr=0000000000000000 rb=41dffffffff9999a br=0000000000000000 x=0 itor_x=0000000000000000 p=2147483646 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK 2p31 rtoi=-2147483648 f=-2147483647 m=1073741824 ca=0 int=-2147483648 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=41e0000000000000 srb=4f000000 bsr=0000000000000000 rb=41e0000000000000 br=0000000000000000 x=0 itor_x=0000000000000000 p=2147483647 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK m2p31m1 rtoi=2147483647 f=-2147483648 m=-1073741824 ca=-2 int=2147483647 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=c1e0000000200000 srb=cf000000 bsr=0000000000000000 rb=c1e0000000200000 br=0000000000000000 x=0 itor_x=0000000000000000 p=2147483646 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK 4e9 rtoi=-294967296 f=-294967295 m=2000000000 ca=-589934592 int=-294967296 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=41edcd6500000000 srb=4f6e6b28 bsr=0000000000000000 rb=41edcd6500000000 br=0000000000000000 x=0 itor_x=0000000000000000 p=-294967297 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK m1e10 rtoi=-1410065408 f=-1410065407 m=-705032704 ca=1474836480 int=-1410065408 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=c202a05f20000000 srb=d01502f9 bsr=0000000000000000 rb=c202a05f20000000 br=0000000000000000 x=0 itor_x=0000000000000000 p=-1410065409 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK 2p63m rtoi=-1024 f=-1023 m=-512 ca=0 int=-1024 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=43dfffffffffffff srb=5f000000 bsr=0000000000000000 rb=43dfffffffffffff br=0000000000000000 x=0 itor_x=0000000000000000 p=-1024 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK 2p63 rtoi=0 f=1 m=0 ca=0 int=0 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=43e0000000000000 srb=5f000000 bsr=0000000000000000 rb=43e0000000000000 br=0000000000000000 x=0 itor_x=0000000000000000 p=0 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK m2p63 rtoi=0 f=1 m=0 ca=0 int=0 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=c3e0000000000000 srb=df000000 bsr=0000000000000000 rb=c3e0000000000000 br=0000000000000000 x=0 itor_x=0000000000000000 p=0 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK 1e300 rtoi=0 f=1 m=0 ca=0 int=0 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=7e37e43c8800759c srb=7f800000 bsr=0000000000000000 rb=7e37e43c8800759c br=0000000000000000 x=0 itor_x=0000000000000000 p=0 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK 1em50 rtoi=0 f=1 m=0 ca=0 int=0 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=0000000000000000 srb=00000000 bsr=0000000000000000 rb=358dee7a4ad4b81f br=0000000000000000 x=0 itor_x=0000000000000000 p=-1 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK big38 rtoi=0 f=1 m=0 ca=0 int=0 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=48078287f49c4a1d srb=7f800000 bsr=0000000000000000 rb=48078287f49c4a1d br=0000000000000000 x=0 itor_x=0000000000000000 p=0 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK nan rtoi=0 f=1 m=0 ca=0 int=0 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=7ff8000000000000 srb=7fc00000 bsr=0000000000000000 rb=7ff8000000000000 br=0000000000000000 x=0 itor_x=0000000000000000 p=0 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK inf rtoi=0 f=1 m=0 ca=0 int=0 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=7ff0000000000000 srb=7f800000 bsr=0000000000000000 rb=7ff0000000000000 br=0000000000000000 x=0 itor_x=0000000000000000 p=0 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
    r#"CHECK minf rtoi=0 f=1 m=0 ca=0 int=0 itor_i=3ff0000000000000 itor_l=4008000000000000 itor_r=fff0000000000000 srb=ff800000 bsr=0000000000000000 rb=fff0000000000000 br=0000000000000000 x=0 itor_x=0000000000000000 p=0 bsr_l=36b8000000000000 rb_i=3ff0000000000000 br_i=0000000000000001"#,
];

#[test]
fn real_conversions_compile_and_match_the_interpreter() {
    let (interp, interp_err) = run(
        SRC,
        &[
            ("XEZIM_REAL_MATH_BYTECODE", "0"),
            ("XEZIM_FALLBACK_SITES", "1"),
        ],
    );
    assert_eq!(checks(&interp), EXPECTED, "interpreter:\n{interp}");
    assert!(
        interp_err.contains("reason=SystemCall_other"),
        "the A/B run did not take the interpreter:\n{interp_err}"
    );
    let (compiled, compiled_err) = run(SRC, &[("XEZIM_FALLBACK_SITES", "1")]);
    assert_eq!(checks(&compiled), EXPECTED, "compiled:\n{compiled}");
    assert!(
        !compiled_err.contains("reason=SystemCall_other"),
        "a conversion stayed on the interpreter:\n{compiled_err}"
    );
    for env in [[("XEZIM_TWO_STATE", "0")], [("XEZIM_METHOD_TIER", "0")]] {
        let (out, _) = run(SRC, &env);
        assert_eq!(checks(&out), EXPECTED, "{env:?}:\n{out}");
    }
}

#[test]
fn explicit_integer_operand_narrows_before_conversion_to_real() {
    let src = SRC
        .replace("$itor(r)", "$itor(integer'(r))")
        .replace("$realtobits(i)", "$realtobits(real'(i))");
    // The explicit integer cast narrows to 32 bits, including for values
    // outside that range. Use the checked int cast from the same vector.
    let expected: Vec<_> = EXPECTED.iter().map(|line| {
        let field = |key: &str| line.split_whitespace()
            .find_map(|word| word.strip_prefix(key)).unwrap();
        let narrowed: i32 = field("int=").parse().unwrap();
        line.replace(&format!("itor_r={}", field("itor_r=")),
                     &format!("itor_r={:016x}", f64::from(narrowed).to_bits()))
    }).collect();
    let (compiled, _) = run(&src, &[]);
    assert_eq!(checks(&compiled), expected, "{compiled}");
}
