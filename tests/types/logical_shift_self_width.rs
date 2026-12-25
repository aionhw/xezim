//! IEEE 1800-2017 §11.4.10: the right operand of a shift is self-determined
//! and cannot widen the shift result when it appears under a logical operator.

use xezim::simulate;

#[test]
fn logical_or_preserves_the_shift_left_operand_width() {
    let sim = simulate(
        r#"
module shell;
  logic phase = 0; always #5 phase = ~phase;
  logic permit = 0;
  logic [1:0] field = 2'b11;
  integer hits = 0;
  initial if (permit || ((~field) >> 1)) hits++;
  always @(posedge phase) if (permit || ((~field) >> 1)) hits++;
  initial begin #6; $display("HITS=%0d", hits); $finish; end
endmodule
"#,
        100,
    )
    .expect("simulate");
    let text = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("HITS=0"),
        "compiled expression was widened:\n{text}"
    );
}

/// §11.4.10: the full self-determined count controls the shift. The first
/// count has only bits above bit 31 set. The second is an in-range control.
#[test]
fn concatenated_shift_count_keeps_its_high_bits() {
    let sim = simulate(
        r#"
module top;
  logic [2:0] data_in = 3'b111;
  logic [1:0] high = 2'b11;
  logic [34:0] low = 0;
  initial begin
    #1 $display("T|%b %b", data_in <<< {high, low}, data_in >> {high, low});
    high = 0;
    low = 1;
    #1 $display("T|%b %b", data_in <<< {high, low}, data_in >> {high, low});
  end
endmodule
"#,
        20,
    )
    .expect("simulate failed");
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|s| s.starts_with("T|"))
        .collect();
    assert_eq!(lines, ["T|000 000", "T|110 011"]);
}

/// §11.4.10: the JIT must use the full shift count, including bits above bit 5.
#[cfg(feature = "jit")]
#[test]
fn jit_shift_counts_do_not_wrap_modulo_64() {
    let src = r#"
module top;
  logic clk = 0;
  logic [36:0] count;
  logic signed [7:0] s = -8'sd8;
  logic [63:0] u = 64'h8000_0000_0000_0001;
  logic [63:0] left, right, unsigned_arith;
  logic [7:0] arith;
  always @(posedge clk) begin
    left <= u << count;
    right <= u >> count;
    unsigned_arith <= u >>> count;
    arith <= s >>> count;
  end
  initial begin
    count = 1;
    repeat (6) begin
      #1 clk = 1;
      #1 clk = 0;
      $display("T|%h %h %h %h", left, right, unsigned_arith, arith);
      case (count)
        1: count = 63;
        63: count = 64;
        64: count = 65;
        65: count = 37'h1800000000;
        default: count = 'x;
      endcase
    end
  end
endmodule
"#;
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("jit_shift_count.sv");
    std::fs::write(&path, src).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .env("XEZIM_JIT", "1")
        .env("XEZIM_JIT_EAGER", "1")
        .env("XEZIM_JIT_VERBOSE", "1")
        .args(["--no-cache", "-s", "top"])
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("compiled 1/1 edge blocks"), "{stderr}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let rows: Vec<_> = stdout.lines().filter(|s| s.starts_with("T|")).collect();
    assert_eq!(
        rows,
        [
            "T|0000000000000002 4000000000000000 4000000000000000 fc",
            "T|8000000000000000 0000000000000001 0000000000000001 ff",
            "T|0000000000000000 0000000000000000 0000000000000000 ff",
            "T|0000000000000000 0000000000000000 0000000000000000 ff",
            "T|0000000000000000 0000000000000000 0000000000000000 ff",
            "T|xxxxxxxxxxxxxxxx xxxxxxxxxxxxxxxx xxxxxxxxxxxxxxxx xx",
        ]
    );
}
