//! §7.4.1, §23.6: a constant scope selector addresses a stored memory;
//! an indexing expression after the memory still selects a packed word.

use std::{fs, process::Command};

#[test]
fn process_loops_compile_flat_and_instance_memory_words() {
    let dir = std::env::temp_dir().join(format!("xezim_process_paths_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.sv");
    fs::write(
        &path,
        r#"
module leaf;
  logic [7:0][39:0] mem;
endmodule
module bank;
  leaf inner();
endmodule
module top;
  bank lanes[0:1]();
  logic [7:0][39:0] flat [0:1];
  logic [63:0] sum = 0;
  initial begin
    for (int i=0; i<8; i++) flat[1][i] = 40'h8a00000000 + i;
    for (int i=0; i<8; i++) lanes[1].inner.mem[i] = 40'h8a00000000 + i;
    for (int i=0; i<8; i++) sum = sum + lanes[1].inner.mem[i];
    if (sum !== 64'h4500000001c || flat[1][7] !== 40'h8a00000007 ||
        lanes[1].inner.mem[0] !== 40'h8a00000000 ||
        lanes[0].inner.mem[7] !== 40'hxxxxxxxxxx) $fatal;
    $display("WORDS_PASS");
    $finish;
  end
endmodule
"#,
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(path)
        .env("XEZIM_PROC_LOOP_STATS", "1")
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.status.success() && text.lines().any(|l| l == "WORDS_PASS"),
        "{text}"
    );
    assert_eq!(
        text.lines()
            .filter(|l| l.starts_with("[PROC-LOOP]") && l.contains("compiled=true"))
            .count(),
        3,
        "{text}"
    );
}

/// §6.21 (#2818): the loop sees the preceding assignment and writes its
/// last register value back before the following display.
#[test]
fn compiled_loop_carries_static_block_local() {
    let dir = std::env::temp_dir().join(format!("xezim_static_loop_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.sv");
    fs::write(
        &path,
        r#"
module top;
  function automatic logic [31:0] step(input logic [31:0] v);
    return v + 3;
  endfunction
  int sum = 0;
  initial begin
    logic [31:0] state;
    state = 7;
    for (int i=0; i<64; i++) begin
      state = step(state);
      sum += state;
    end
    $display("RESULT %0d %0d", state, sum);
  end
endmodule
"#,
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(path)
        .env("XEZIM_PROC_LOOP_STATS", "1")
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.status.success() && text.lines().any(|l| l == "RESULT 199 6688"),
        "{text}"
    );
    assert_eq!(
        text.lines()
            .filter(|l| l.starts_with("[PROC-LOOP]") && l.contains("compiled=true"))
            .count(),
        1,
        "{text}"
    );
}

/// §4.9.4, §10.4.2. Both memory layouts must return the previous word
/// on a simultaneous read and write, including across instance boundaries.
#[test]
fn sram_word_and_lane_read_before_write() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/bench-memory/sram_tb.sv");
    for (layout, depth) in [("MEM_CELLS=0", "MEM_DEEP=0"), ("MEM_CELLS=2", "MEM_DEEP=1")] {
        let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["--no-cache", "--error-exit", "-s", "top", "-D", layout, "-D", depth])
            .arg(path)
            .arg("+cycles=192")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && text.contains("CHECKSUM 93cd5882") && text.contains("TEST PASSED"),
            "{layout} {depth}: {text} {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// §6.21, §23.8. Reads in sibling banks retain signedness, real values
/// and four-state words. The function argument shadows the bank's data.
#[test]
fn memory_bank_signal_scope_and_types() {
    let sim = xezim::simulate(
        r#"
module bank #(parameter int N = 1);
  logic signed [7:0] data;
  logic [7:0] words [0:1];
  real offset;
  function automatic int sample(input int data);
    return data + N;
  endfunction
  initial begin
    data = -N;
    offset = N + 0.25;
    words[0] = N;
    words[1] = 8'hxz;
    repeat (2) begin
      #1;
      $display("bank %0d %0d %0d %0.2f %h %h", N, data + 0, sample(10), offset, words[0], words[1]);
    end
  end
endmodule
module top;
  int data = 99;
  bank #(3) a();
  bank #(5) b();
  initial #3 $display("top %0d",data);
endmodule
"#,
        10,
    )
    .unwrap();
    let lines: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    for expected in ["bank 3 -3 13 3.25 03 xz", "bank 5 -5 15 5.25 05 xz"] {
        assert_eq!(lines.iter().filter(|&&s| s == expected).count(), 2, "{lines:?}");
    }
    assert!(lines.contains(&"top 99"), "{lines:?}");
}
