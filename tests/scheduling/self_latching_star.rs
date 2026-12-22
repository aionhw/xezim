//! IEEE 1800-2023 §9.4.2.2, §4.4: an `@*` block that reads a variable and
//! then overwrites it (`d = sel ? in : q; q = aq;`) depends on how often it
//! runs. When `sel` follows the clock edge through logic, its change comes
//! after `aq`'s and wakes the block again; that run reads the new `q`. The
//! LRM leaves that order open (§4.7), so the second run is opt-in:
//! `--always-rerun-late-inputs` or `XEZIM_ALWAYS_RERUN_LATE_INPUTS=1`.

use std::process::Command;

const HEAD: &str =
    "module ff #(parameter W = 8)(input clk, input [0:W-1] din, output [0:W-1] dout);
  reg [0:W-1] int_dout;
  always @(posedge clk) int_dout <= din;
  assign dout = int_dout;
endmodule
module latch(input [7:0] in, input [7:0] aq, input s, output reg [7:0] d);
  reg [7:0] q;
  always @(*) begin d = s ? in : q; q = aq; end
endmodule
module tb;
  reg clk = 0; integer k;
  reg [7:0] in = 8'h40; reg s = 1, one = 1;
  always @(posedge clk) begin s <= (k % 4) == 3; in <= in + 1; end
  wire w1 = s & one, w2 = w1 & one, w3 = w2 & one;
";

const FLAG: &str = "--always-rerun-late-inputs";

/// Six clocks of `body` with the second run on, printing `show` (a
/// `$display` argument list).
fn run(tag: &str, body: &str, show: &str) -> Vec<String> {
    run_with(tag, body, show, &["--no-cache", FLAG], &[])
}

fn run_env(tag: &str, body: &str, show: &str, env: &[(&str, &str)]) -> Vec<String> {
    run_with(tag, body, show, &["--no-cache", FLAG], env)
}

fn run_with(
    tag: &str,
    body: &str,
    show: &str,
    flags: &[&str],
    env: &[(&str, &str)],
) -> Vec<String> {
    let src = format!(
        "{HEAD}{body}
  initial begin
    for (k = 0; k < 6; k = k + 1) begin
      #1 clk = 1;
      #1 $display(\"R|\", {show});
      clk = 0;
    end
    $finish;
  end
endmodule
"
    );
    let dir = std::env::temp_dir().join(format!("xezim_self_latch_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tb.sv"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(flags)
        .args(["-s", "tb", "tb.sv"])
        .envs(env.iter().copied())
        .output()
        .expect("run xezim");
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let _ = std::fs::remove_dir_all(&dir);
    text.lines()
        .filter_map(|l| l.strip_prefix("R|").map(str::to_string))
        .collect()
}

/// `d` holds `aq` until the select is up again.
const HELD: [&str; 6] = ["40 40", "40 40", "40 40", "40 44", "44 44", "44 44"];

const SCALAR: &str = "reg [7:0] aq = 8'h11, q, d; always @(posedge clk) aq <= d;
  always @(*) begin d = w2 ? in : q; q = aq; end";

/// Without the switch the block runs once, after its inputs have settled, and
/// reads the `q` of the clock before: `aq` swaps between two values.
#[test]
fn without_the_switch_the_block_runs_once() {
    let show = "\"%h %h\", aq, d";
    let once = ["40 11", "11 40", "40 11", "11 44", "44 11", "11 44"];
    assert_eq!(run_with("off", SCALAR, show, &["--no-cache"], &[]), once);
    let env = [("XEZIM_ALWAYS_RERUN_LATE_INPUTS", "1")];
    assert_eq!(run_with("env", SCALAR, show, &["--no-cache"], &env), HELD);
}

/// The prepared design a cached run stores carries the second run, so a run
/// with the other setting must not replay it.
#[test]
fn the_design_cache_keeps_the_settings_apart() {
    let show = "\"%h %h\", aq, d";
    let cache = std::env::temp_dir().join(format!("xezim_self_latch_cache_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    let dir = cache.to_str().unwrap();
    let on = run_with("cache", SCALAR, show, &["--cache-dir", dir, FLAG], &[]);
    let off = run_with("cache", SCALAR, show, &["--cache-dir", dir], &[]);
    let again = run_with("cache", SCALAR, show, &["--cache-dir", dir, FLAG], &[]);
    let _ = std::fs::remove_dir_all(&cache);
    assert_eq!(on, HELD);
    assert_eq!(off[..2], ["40 11", "11 40"]);
    assert_eq!(again, HELD);
}

#[test]
fn a_later_select_runs_the_block_again() {
    let show = "\"%h %h\", aq, d";
    for (tag, body) in [
        (
            "scalar",
            "reg [7:0] aq = 8'h11, q, d; always @(posedge clk) aq <= d;
  always @(*) begin d = w2 ? in : q; q = aq; end",
        ),
        (
            "if",
            "reg [7:0] aq = 8'h11, q, d; always @(posedge clk) aq <= d;
  always @(*) begin if (w2) d = in; else d = q; if (one) q = aq; end",
        ),
        (
            "case",
            "reg [7:0] aq = 8'h11, q, d; always @(posedge clk) aq <= d;
  always @(*) begin case (w3) 1'b1: d = in; default: d = q; endcase q = aq; end",
        ),
        (
            "through_ports",
            "wire [7:0] d, aq; ff f(clk, d, aq); latch l(in, aq, w3, d);",
        ),
        (
            "array_element",
            "wire [7:0] aq; reg [7:0] q[0:1], d; ff f(clk, d, aq);
  always @(*) begin d = w2 ? in : q[1]; q[1] = aq; end",
        ),
    ] {
        assert_eq!(run(tag, body, show), HELD, "{tag}");
    }
}

/// The shape of a generated instruction buffer: each entry keeps its slice of
/// one wide register.
#[test]
fn a_generated_buffer_holds_its_entries() {
    let body = "wire [0:15] aq; reg [0:15] ad; ff #(16) f(clk, ad, aq);
  reg [7:0] q[0:1], d[0:1]; genvar i;
  generate for (i = 0; i < 2; i = i + 1) begin : g
    always @(*) begin
      if (i == 0) d[0] = w2 ? in : q[0];
      if (i > 0) d[i] = w3 ? in + 1 : q[i];
      ad[i*8:(i+1)*8-1] = d[i];
      q[i] = aq[i*8:(i+1)*8-1];
    end
  end endgenerate";
    assert_eq!(
        run("buffer", body, "\"%h %h %h\", aq, d[0], d[1]"),
        [
            "4041 40 41",
            "4041 40 41",
            "4041 40 41",
            "4041 44 45",
            "4445 44 45",
            "4445 44 45"
        ]
    );
}

/// With nothing arriving after the overwritten variable's source, the block
/// runs once and its own write doesn't wake it.
#[test]
fn a_single_wake_keeps_the_old_value() {
    let lag = "reg [7:0] p = 1, b = 0, c = 0; always @(posedge clk) p <= p + 1;
  always @(*) begin c = b; b = p; end";
    assert_eq!(
        run("lag", lag, "\"%0d %0d\", p, c"),
        ["2 0", "3 2", "4 3", "5 4", "6 5", "7 6"]
    );
    let late_source = "reg [7:0] r = 1, q = 0, d; always @(posedge clk) r <= r + 1;
  wire [7:0] x1 = r ^ {8{one}}, x2 = x1 ^ {8{one}}, aq = x2 + 8'd0;
  always @(*) begin d = q + w1; q = aq; end";
    assert_eq!(
        run("late_source", late_source, "\"%0d %0d\", aq, d"),
        ["2 1", "3 2", "4 3", "5 5", "6 5", "7 6"]
    );
}

/// A count through a temporary advances once per change of its input.
#[test]
fn a_count_through_a_temporary_runs_once() {
    let body = "reg [7:0] q = 0, t, p = 0; always @(posedge clk) p <= p + 1;
  always @(p) begin t = q + 1; q = t; end";
    assert_eq!(
        run("count", body, "\"%0d\", q"),
        ["1", "2", "3", "4", "5", "6"]
    );
}

/// A state the block steers by: a second run would take a second step.
#[test]
fn a_state_steered_by_itself_steps_once() {
    let body = "reg [7:0] st = 0, a = 0; always @(posedge clk) a <= a + 1;
  always @(a or w3) begin
    case (st) 0: st = a; 1: st = a + w3; 2: st = a; default: st = 0; endcase
  end";
    assert_eq!(
        run("fsm", body, "\"%0d\", st"),
        ["1", "2", "3", "0", "5", "0"]
    );
    let body = "reg [7:0] st = 0, a = 0; always @(posedge clk) a <= a + 1;
  always @(a or w3) begin if (st == 1) st = a + 8; else st = a; end";
    assert_eq!(
        run("fsm_if", body, "\"%0d\", st"),
        ["1", "10", "3", "4", "5", "6"]
    );
}

/// `w` sits behind four gates, but its change comes from the register at the
/// last one, together with `aq`.
#[test]
fn a_deep_gate_that_changes_early_runs_the_block_once() {
    let body = "reg k1 = 0, on = 1; reg [7:0] aq = 8'h11, x = 8'h40, q, d;
  wire a1 = on & one, a2 = a1 & one, a3 = a2 & one, w = a3 & k1;
  always @(*) begin d = w ? x : q; q = aq; end
  always @(posedge clk) begin k1 <= ~k1; aq <= d + 1; x <= x + 1; end";
    assert_eq!(
        run("last_gate", body, "\"%h %h\", aq, d"),
        ["xx 41", "42 xx", "xx 43", "44 xx", "xx 45", "46 xx"]
    );
}

#[test]
fn the_level_parallel_settle_runs_the_block_again() {
    let body = "reg [7:0] aq = 8'h11, q, d; always @(posedge clk) aq <= d;
  always @(*) begin d = w2 ? in : q; q = aq; end";
    for mode in ["XEZIM_BSP_SETTLE", "XEZIM_BSP_SHADOW"] {
        let got = run_env(mode, body, "\"%h %h\", aq, d", &[(mode, "1")]);
        assert_eq!(got, HELD, "{mode}");
    }
}

/// A count that a write on only some paths, or of only some bits, comes before
/// still carries over from the last run.
#[test]
fn a_count_behind_a_partial_write_steps_once() {
    for (tag, first) in [
        ("if", "if (off) n = 0;"),
        ("one_branch", "if (off) n = 0; else x = 0;"),
        ("case", "case (off) 1'b1: n = 0; endcase"),
        ("bits", "n[7:6] = 0;"),
    ] {
        let body = format!(
            "reg [7:0] aq = 8'h11, q, d, n = 0, t, x; reg off = 0; always @(posedge clk) aq <= d;
  always @(*) begin {first} t = n + 1; n = t; d = w2 ? in : q; q = aq; end"
        );
        assert_eq!(
            run(&format!("count_{tag}"), &body, "\"%0d\", n"),
            ["2", "3", "4", "5", "6", "7"],
            "{tag}"
        );
    }
}

/// A temporary that every path writes first carries nothing over.
#[test]
fn a_temporary_written_on_every_path_allows_the_second_run() {
    for (tag, pick) in [
        ("if", "if (w2) t = in; else t = q;"),
        ("case", "case (w2) 1'b1: t = in; default: t = q; endcase"),
    ] {
        let body = format!(
            "reg [7:0] aq = 8'h11, q, d, t; always @(posedge clk) aq <= d;
  always @(*) begin {pick} d = t; q = aq; end"
        );
        assert_eq!(
            run(&format!("temporary_{tag}"), &body, "\"%h %h\", aq, d"),
            HELD,
            "{tag}"
        );
    }
}

/// §20.2: the input values of a block's last run belong to a checkpoint. The
/// clock after the save changes `aq` to the value it had when `$restart` ran.
#[test]
fn a_restart_goes_back_to_the_inputs_of_the_saved_run() {
    let dir = std::env::temp_dir().join(format!("xezim_self_latch_restart_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = format!(
        "{HEAD}  reg [7:0] aq = 8'h11, q, d; always @(posedge clk) aq <= d;
  always @(*) begin d = w2 ? in : q; q = aq; end
  integer f;
  initial begin
    for (k = 0; k < 6; k = k + 1) begin
      #1 clk = 1;
      #1 $display(\"R|%h %h\", aq, d);
      clk = 0;
      if (k == 3) #1 $save(\"s.ckpt\");
      if (k == 4) begin
        f = $fopen(\"again\", \"r\");
        if (f == 0) begin
          f = $fopen(\"again\", \"w\");
          $fclose(f);
          $restart(\"s.ckpt\");
        end
      end
    end
    $finish;
  end
endmodule
"
    );
    std::fs::write(dir.join("tb.sv"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", FLAG, "-s", "tb", "tb.sv"])
        .output()
        .expect("run xezim");
    let text = String::from_utf8_lossy(&out.stdout);
    let got: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("R|")).collect();
    let mut expected = HELD.to_vec();
    expected.insert(5, HELD[4]);
    assert_eq!(got, expected, "{}", String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}
