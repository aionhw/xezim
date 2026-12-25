//! A `unique`, `unique0` or `priority` statement in a combinational block
//! runs as compiled code, violation checks included (§12.4.2, §12.5.3). It ran
//! on the AST interpreter, about 20 times slower than the same statement
//! without the qualifier.
//!
//! Pins that no statement falls back to the interpreter, and what the checks
//! report: a violation once, with its location; none for a zero-delay glitch,
//! which the block's next run discards without touching another block's report
//! (§12.4.2.1); and no second copy when a two-state run stops at an x read and
//! the block runs again on the four-state executor. Each runs with two-state
//! islands on and off, and with the JIT asked for (a build without it ignores
//! that).

use std::process::Command;

const MODES: [&[(&str, &str)]; 3] = [
    &[],
    &[("XEZIM_TWO_STATE", "0")],
    &[("XEZIM_JIT", "1")],
];

fn run(src: &str, envs: &[(&str, &str)]) -> String {
    // Unique per call: these tests run as parallel threads of one process.
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_combqual_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tb.sv");
    std::fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "--sv", "--no-cache", "-s", "top"])
        .arg(&path)
        .env_remove("XEZIM_JIT")
        .env_remove("XEZIM_AOT")
        .envs(envs.iter().copied())
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{envs:?}: {text}");
    text
}

/// `line:col: message` of each violation report, in order.
fn reports(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| l.contains(" violation)"))
        .map(|l| l.rsplit_once(".sv:").map_or(l, |(_, r)| r).to_string())
        .collect()
}

/// The same block four times, with `@` standing for each qualifier.
const DECODE: &str = r#"module top;
  logic [7:0] n = 0;
  logic [7:0] c, i, z;
  always_comb begin
    c = 0; i = 0; z = 0;
    @ case (n[1:0])
      2'd0: c = n;
      2'd1: c = n ^ 8'h5a;
      2'd2: c = {n[3:0], n[7:4]};
      2'd3: c = ~n;
    endcase
    @ if (n[7:6] == 2'd0) i = 8'd1;
    else if (n[7:6] == 2'd1) i = n + 8'd3;
    else if (n[7]) i = n - 8'd9;
    @ casez (n)
      8'b1???????: z = 8'd7;
      8'b01??????: z = 8'd6;
      8'b001?????: z = 8'd5;
      8'b0001????: z = 8'd4;
      8'b00001???: z = 8'd3;
      8'b000001??: z = 8'd2;
      8'b0000001?: z = 8'd1;
      8'b0000000?: z = 8'd0;
    endcase
  end
  logic [31:0] sum = 0;
  initial begin
    repeat (300) begin #1 sum = {sum[30:0], sum[31]} ^ {8'd0, c, i, z}; n = n + 8'd37; end
    $display("sum %h", sum);
    $finish;
  end
endmodule
"#;

#[test]
fn qualified_statements_in_always_comb_stay_off_the_interpreter() {
    // The checksum and the number of statements the interpreter ran.
    let measure = |q: &str, envs: &[(&str, &str)]| {
        let src = DECODE.replace('@', q);
        let text = run(&src, &[envs, &[("XEZIM_PROFILE_TIMING", "1")]].concat());
        assert_eq!(reports(&text), [""; 0], "{q} {envs:?}");
        let word = |key: &str| {
            let rest = text.split(key).nth(1);
            let word = rest.and_then(|r| r.split_whitespace().next());
            word.unwrap_or_else(|| panic!("no {key}: {text}")).to_string()
        };
        (word("sum "), word(" fallbacks="))
    };
    for envs in MODES {
        let plain = measure("", envs);
        for q in ["unique", "unique0", "priority"] {
            assert_eq!(measure(q, envs), plain, "{q} {envs:?}");
        }
    }
}

#[test]
fn a_glitch_is_discarded_and_a_lasting_violation_is_reported_once() {
    let src = r#"module blk (input logic a, na, p, q, b, c, output logic y, z);
  always_comb
    unique if (a) y = b;
    else if (na) y = c;
  always_comb
    unique case (1'b1)
      p: z = b;
      q: z = c;
    endcase
endmodule
module top;
  logic a = 0, na = 1, p = 1, q = 0, b = 0, c = 1, y, z;
  blk u (.*);
  always @(a) na <= !a;
  initial begin
    #1 a = 1; q = 1;
    #1 $display("y %b z %b", y, z);
    a = 0; q = 0;
    #1 $display("y %b z %b", y, z);
    p = 0;
    #1 $finish;
  end
endmodule
"#;
    for envs in MODES {
        let text = run(src, envs);
        assert!(text.contains("y 0 z 0\ny 1 z 0\n"), "{envs:?}: {text}");
        assert_eq!(
            reports(&text),
            [
                "6:12: Warning: unique case statement: multiple items match (unique violation)",
                "6:12: Warning: unique case statement: no item matches (unique violation)",
            ],
            "{envs:?}: {text}"
        );
    }
}

/// Each block reports a violation, then reads `c`, which is x: the two-state
/// run stops there and the four-state executor runs the block from its start.
#[test]
fn a_run_that_stops_at_an_x_read_reports_once() {
    let src = r#"module top;
  logic clk = 0;
  logic [1:0] s = 0;
  logic [7:0] a = 1, b = 2, c = 3, y, z, w, v;
  always_comb begin
    unique case (s)
      2'd0: y = a;
      2'd1: y = b;
    endcase
    z = c + 8'd1;
  end
  always_ff @(posedge clk) begin
    unique if (s == 0) w <= a;
    else if (s == 1) w <= b;
    v <= c + 8'd1;
  end
  initial begin
    #1 clk = 1;
    #1 clk = 0;
    s = 2; c = 'x;
    #1 clk = 1;
    #1 $display("y %0d z %h w %0d v %h", y, z, w, v);
    $finish;
  end
endmodule
"#;
    for envs in MODES {
        let text = run(src, envs);
        assert!(text.contains("y 1 z xx w 1 v xx\n"), "{envs:?}: {text}");
        assert_eq!(
            reports(&text),
            [
                "6:12: Warning: unique case statement: no item matches (unique violation)",
                "13:12: Warning: unique if statement: no condition matches (unique violation)",
            ],
            "{envs:?}: {text}"
        );
    }
}

/// A `casex` with enough items for the jump table sends a selector with x bits
/// to a compare chain. A miss there was reported by the chain's check and again
/// by the path for no match.
#[test]
fn an_unknown_selector_that_matches_no_item_is_reported_once() {
    let src = r#"module top;
  logic clk = 0;
  logic [3:0] s = 0;
  logic [3:0] y, z;
  always_comb
    unique casex (s) 4'd0: z = 0; 4'd1: z = 1; 4'd2: z = 2; 4'd3: z = 3;
      4'd4: z = 4; 4'd5: z = 5; 4'd6: z = 6; 4'd7: z = 7; endcase
  always @(posedge clk)
    unique casex (s) 4'd0: y <= 0; 4'd1: y <= 1; 4'd2: y <= 2; 4'd3: y <= 3;
      4'd4: y <= 4; 4'd5: y <= 5; 4'd6: y <= 6; 4'd7: y <= 7; endcase
  initial begin
    #1 clk = 1;
    #1 clk = 0;
    s = 4'b1x00;
    #1 clk = 1;
    #1 $display("y %0d z %0d", y, z);
    $finish;
  end
endmodule
"#;
    for envs in MODES {
        let text = run(src, envs);
        assert!(text.contains("y 0 z 0\n"), "{envs:?}: {text}");
        let miss = "Warning: unique case statement: no item matches (unique violation)";
        assert_eq!(
            reports(&text),
            [format!("6:12: {miss}"), format!("9:12: {miss}")],
            "{envs:?}: {text}"
        );
    }
}

/// A selector that is not one-hot reports a violation, then takes the `'x`
/// default of the multiplexer after it. Where a two-state run hands the block
/// to the four-state executor at that constant, the report still comes once.
#[test]
fn a_run_that_stops_at_an_x_constant_reports_once() {
    let src = r#"module top;
  function automatic [7:0] pick(input [7:0] other, input [31:0] d, input [3:0] s);
    casez (s)
      4'b???1: pick = d[7:0];
      4'b??1?: pick = d[15:8];
      4'b?1??: pick = d[23:16];
      4'b1???: pick = d[31:24];
      default: pick = other;
    endcase
  endfunction
  logic [3:0] s = 1;
  logic [7:0] n = 0;
  logic [7:0] y;
  always_comb begin
    unique if (s[1:0] == 1) begin end
    else if (s[1:0] == 2) begin end
    y = pick(8'bx, {n, ~n, n + 8'd1, n ^ 8'h5a}, s);
  end
  initial begin
    #1 $display("y %h", y);
    s = 2;
    #1 $display("y %h", y);
    s = 0;
    #1 $display("y %h", y);
    s = 1; n = 1;
    #1 $display("y %h", y);
    $finish;
  end
endmodule
"#;
    for envs in MODES {
        let text = run(src, envs);
        assert!(text.contains("y 5a\ny 01\ny xx\ny 5b\n"), "{envs:?}: {text}");
        assert_eq!(
            reports(&text),
            ["15:12: Warning: unique if statement: no condition matches (unique violation)"],
            "{envs:?}: {text}"
        );
    }
}
