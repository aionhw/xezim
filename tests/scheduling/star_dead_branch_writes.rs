//! IEEE 1800-2023 §9.4.2.2: `@*` adds every signal the statement reads, and
//! leaves out only names that appear solely as targets. A write in a branch
//! that can never run must not take a signal out of the list: another
//! process drives it, and its change has to run the block.

use std::process::Command;

fn run(tag: &str, src: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("xezim_star_dead_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tb.sv"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "-s", "tb", "tb.sv"])
        .output()
        .expect("run xezim");
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let _ = std::fs::remove_dir_all(&dir);
    text.lines()
        .filter_map(|l| l.strip_prefix("R|").map(str::to_string))
        .collect()
}

/// `n` entries, all changing on each clock: `m[i]` reads `q[i]` and `m[i-1]`.
/// Every `m` entry ends up equal to the selected `q[0]`.
fn chain(tag: &str, n: usize, w: usize, muxes_first: bool, mux: &str) {
    let regs = format!(
        "  generate for (i = 0; i < {n}; i = i + 1) begin : g
    always @(*) q[i] = aq[i*{w} +: {w}];
  end endgenerate\n"
    );
    let muxes = format!(
        "  generate for (i = 0; i < {n}; i = i + 1) begin : h
    always @(*) begin {mux} end
  end endgenerate\n"
    );
    let body = if muxes_first {
        muxes + &regs
    } else {
        regs + &muxes
    };
    let last = n - 1;
    let src = format!(
        "module tb;
  reg clk = 0; integer k; genvar i;
  reg [{last}:0] sel = 1;
  reg [{w}-1:0] q[0:{last}], m[0:{last}], v = 0;
  reg [{n}*{w}-1:0] aq;
  always @(posedge clk) aq <= {{{n}{{v}}}};
{body}
  initial begin
    for (k = 0; k < 5; k = k + 1) begin
      #1 clk = 1;
      #1 $display(\"R|%0d %0d %0d %0d\", v, m[0], m[1], m[{last}]);
      clk = 0;
      v = v + 7;
    end
    $finish;
  end
endmodule
"
    );
    let want: Vec<String> = (0..5)
        .map(|k| vec![(k * 7).to_string(); 4].join(" "))
        .collect();
    assert_eq!(run(tag, &src), want, "{tag}");
}

const IF_CHAIN: &str = "if (i == 0) m[0] = sel[0] ? q[0] : 0;
      if (i >= 1) m[i] = (sel[i] ? q[i] : 0) | m[i-1];";

#[test]
fn a_generated_mux_chain_settles() {
    chain("two", 2, 8, false, IF_CHAIN);
    chain("long", 16, 8, false, IF_CHAIN);
    chain("wide", 4, 110, false, IF_CHAIN);
    chain("muxes_first", 4, 8, true, IF_CHAIN);
}

#[test]
fn a_generated_case_chain_settles() {
    let mux = "case (i) 0: m[0] = sel[0] ? q[0] : 0;
      default: m[i] = (sel[i] ? q[i] : 0) | m[i-1]; endcase";
    chain("case_chain", 4, 8, false, mux);
}

/// Only `w` changes, and only its own process drives it.
#[test]
fn a_dead_write_does_not_hide_the_signal() {
    let want: Vec<String> = (1..5)
        .map(|k| format!("{} {}", k * 3, k * 3 + 16))
        .collect();
    for (tag, body) in [
        ("if", "if (0) w = 0; o = w + c;"),
        ("if_self", "if (0) w = w + 1; o = w + c;"),
        ("else", "if (1) o = w + c; else w = c;"),
        ("part", "if (0) w[3:0] = w[7:4]; o = w + c;"),
        ("nonblocking", "if (0) w <= 0; o = w + c;"),
        (
            "nested",
            "if (c != 0) begin if (2 < 1) w = 0; o = w + c; end",
        ),
        (
            "loop",
            "for (j = 0; j < 2; j = j + 1) begin if (0) w = 0; o = w + c; end",
        ),
        (
            "case",
            "case (2) 1: w = c; 2: o = w + c; default: w = 0; endcase",
        ),
        (
            "case_default",
            "case (7) 1, 2: w = c; default: o = w + c; endcase",
        ),
    ] {
        let src = format!(
            "module tb;
  reg clk = 0; integer k, j;
  reg [7:0] w = 0, c = 16, o;
  always @(posedge clk) w <= w + 3;
  always @(*) begin {body} end
  initial begin
    for (k = 0; k < 4; k = k + 1) begin
      #1 clk = 1; #1 $display(\"R|%0d %0d\", w, o); clk = 0;
    end
    $finish;
  end
endmodule
"
        );
        assert_eq!(run(tag, &src), want, "{tag}");
    }
}

/// A live blocking write still doesn't wake the block that makes it.
#[test]
fn a_live_write_does_not_wake_its_own_block() {
    let src = r#"module tb;
  reg a = 0, b = 0; reg [7:0] t, o, runs = 0;
  always @(*) begin
    if (0) t = b;
    t = a; t = t + 1; o = t;
    runs = runs + 1;
  end
  initial begin
    #1 a = 1; #1 $display("R|%0d %0d", o, runs);
    a = 0; #1 $display("R|%0d %0d", o, runs);
    $finish;
  end
endmodule
"#;
    assert_eq!(run("rules", src), ["2 1", "1 2"]);
}

/// A dead branch's own variable is no signal of the module (§6.21), and a
/// sized condition counts as live: `~1'b1` is 0, so `w` is written here.
#[test]
fn dead_locals_and_sized_conditions_add_no_wake() {
    let src = r#"module tb;
  integer k = 0, r1 = 0, r2 = 0;
  reg [3:0] a = 5, o, w = 0, p;
  always @(*) begin
    if (0) begin : d
      integer k;
      k = a; o = k;
    end
    o = a; r1 = r1 + 1;
  end
  always @(*) begin
    if (~1'b1) p = a; else w = a;
    p = w; r2 = r2 + 1;
  end
  initial begin
    #1 a = 6; #1 k = 1; #1 k = 2;
    #1 $display("R|%0d %0d %0d %0d", o, r1, p, r2);
    $finish;
  end
endmodule
"#;
    assert_eq!(run("locals", src), ["6 1 6 1"]);
}

/// A dead branch's reads stay apart from the bits a live write covers, and
/// its own variables stay out beside a nonblocking write or a delay too.
#[test]
fn dead_reads_and_locals_beside_live_writes() {
    let src = r#"module tb;
  integer k = 0, r1 = 0, r2 = 0, r3 = 0, s1, s2, s3;
  reg [7:0] v = 0; reg [3:0] a = 5, sink, o1, w, p, o2, q, o3;
  always @(*) begin
    if (0) sink = v[7:4];
    v[3:0] = a; o1 = v[3:0]; r1 = r1 + 1;
  end
  always @(*) begin
    if (0) begin : d
      integer k;
      k = a; o2 = k;
    end
    w <= a; p = w; r2 = r2 + 1;
  end
  always @(*) begin
    if (0) begin : e
      integer k;
      k = a; o3 = k;
    end
    #0 q = a; r3 = r3 + 1;
  end
  initial begin
    #1 a = 6;
    #1 s1 = r1; s2 = r2; s3 = r3;
    #1 v[7:4] = 3;
    #1 k = 1;
    #1 k = 2;
    #1 $display("R|%0d %0d %0d %0h %0d %0d", r1 - s1, r2 - s2, r3 - s3, v, p, q);
    $finish;
  end
endmodule
"#;
    assert_eq!(run("beside", src), ["1 0 0 36 6 6"]);
}
