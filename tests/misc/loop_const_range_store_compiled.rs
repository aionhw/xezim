//! A `for (int j ...)` loop too long to unroll (more than 64 trips) takes the
//! register-backed compiled path only when every store in its body has a
//! shape that path knows. A constant part-select of a signal
//! (`v[W-1:0] = a[j]`, §11.5.1) was not one of them, so a read mux over a
//! packed array ran every iteration on the AST interpreter, about 1 ms per
//! evaluation for 256 entries.
//!
//! Pins the values (blocking stores into narrow and wider-than-64-bit
//! signals, a partial store that must keep the other bits, and nonblocking
//! stores in a clocked loop) against a checksum computed independently from
//! the stimulus, and asserts the loops compile (no `For_init_vardecl`
//! fallback reported).

use std::process::Command;
use std::time::{Duration, Instant};

#[test]
fn long_loop_with_constant_part_select_stores_compiles_and_matches() {
    let src = r#"module mux #(parameter int N = 200) (
  input  logic              clk,
  input  logic [31:0]       addr,
  input  logic [N-1:0][21:0] arr,
  input  logic [1:0][N-1:0][1:0] bht,
  output logic [21:0]       out,
  output logic [1:0]        b1,
  output logic [95:0]       wide,
  output logic [15:0]       acc
);
  initial acc = 16'hFFFF;
  always_comb begin
    out[21:0] = '0;
    b1[1:0] = '0;
    wide = {96{1'b1}};
    for (int j = 0; j < N; j++) begin
      if (addr[9:2] == 8'(j)) begin
        out[21:0] = arr[j];
        b1[1:0] = bht[1][j];
        wide[90:70] = arr[j][20:0];
      end
    end
  end
  always @(posedge clk) begin
    for (int j = 0; j < N; j++) begin
      if (addr[9:2] == 8'(j)) acc[11:4] <= arr[j][7:0];
    end
  end
endmodule
module tb;
  localparam int N = 200;
  logic clk = 0;
  logic [31:0] addr = 0;
  logic [N-1:0][21:0] arr;
  logic [1:0][N-1:0][1:0] bht;
  logic [21:0] out;
  logic [1:0] b1;
  logic [95:0] wide;
  logic [15:0] acc;
  logic [31:0] csum = 0;
  mux #(.N(N)) u (.clk(clk), .addr(addr), .arr(arr), .bht(bht), .out(out), .b1(b1), .wide(wide), .acc(acc));
  initial begin
    for (int i = 0; i < N; i++) begin
      arr[i] = 22'(i * 7 + 3);
      bht[0][i] = 2'((i * 3) % 4);
      bht[1][i] = 2'((i * 3 + 1) % 4);
    end
    for (int k = 0; k < 600; k++) begin
      addr = 32'(((k * 37) % 256) * 4);
      #1;
      csum = csum * 31 + 32'(out) + (32'(b1) << 22) + wide[95:64] + wide[63:32] + wide[31:0];
      clk = 1;
      #1;
      csum = csum * 31 + 32'(acc);
      clk = 0;
    end
    $display("CSUM=%08x", csum);
    $finish;
  end
endmodule
"#;
    let text = run_profiled("long", src);
    // Computed from the stimulus outside the simulator.
    assert!(
        text.contains("CSUM=e932dd50"),
        "checksum mismatch or missing:\n{text}"
    );
    assert!(
        !text.contains("For_init_vardecl"),
        "loop fell back to AST interpretation:\n{text}"
    );
}

/// §12.7.1, §11.5.1: a loop the unroller takes still unrolls when its body
/// stores a constant part-select. As a register-backed loop, these two ran
/// more than twice the instructions: a counter, a compare, a branch and
/// run-time indices per trip. `pk[1:0]` selects two bytes of a packed array
/// (§7.4.1), a store that is left to the interpreter.
#[test]
fn short_loops_with_constant_part_select_stores_still_unroll() {
    let src = r#"module top;
  logic [7:0][7:0] a;
  logic [2:0] s;
  logic [15:0] out;
  logic [3:0][7:0] pk;
  logic [31:0] c;
  always_comb begin
    out = 0;
    for (int i = 0; i < 8; i++) if (s == 3'(i)) out[7:0] = a[i];
  end
  always_comb begin
    pk = 0;
    for (int i = 0; i < 8; i++) if (s == 3'(i)) pk[1:0] = {a[i], a[7-i]};
  end
  initial begin
    c = 0;
    a = 64'h0123456789abcdef;
    for (int n = 0; n < 1000; n++) begin
      s = 3'(n * 5);
      a[n % 8] = 8'(n);
      #1;
      c = c * 31 + 32'(out) + pk;
    end
    $display("CSUM=%h", c);
    $finish;
  end
endmodule
"#;
    let text = run_profiled("short", src);
    assert!(
        text.contains("CSUM=46680a46"),
        "checksum mismatch or missing:\n{text}"
    );
    let insns: u64 = text
        .split_once(" insns=")
        .and_then(|(_, rest)| rest.split_whitespace().next()?.parse().ok())
        .unwrap_or_else(|| panic!("no instruction count:\n{text}"));
    assert!(
        insns < 80_000,
        "{insns} instructions: a loop did not unroll\n{text}"
    );
}

/// §6.21, §12.7.1: a loop variable hides one of the same name in an
/// enclosing loop, also when the outer loop is short enough to unroll and
/// the inner one is not: the inner loop read the outer one's constant and
/// never ended.
#[test]
fn a_long_loop_hides_the_variable_of_a_short_loop_around_it() {
    let src = r#"module top;
  logic [99:0][7:0] a;
  logic [15:0] v;
  logic [31:0] n;
  logic [6:0] s;
  always_comb begin
    v = 0;
    n = 0;
    for (int i = 0; i < 4; i++) begin
      n[15:0] = n[15:0] + 16'(i);
      for (int i = 0; i < 100; i++) if (s == 7'(i)) v[7:0] = a[i];
      n[31:16] = n[31:16] + 16'(i);
    end
  end
  initial begin
    for (int k = 0; k < 100; k++) a[k] = 8'(k * 3);
    for (int k = 0; k < 4; k++) begin
      s = 7'(k * 19);
      #1 $display("T %h %h", v, n);
    end
    $finish;
  end
endmodule
"#;
    let text = run_profiled("shadow", src);
    // a[0], a[19], a[38], a[57], and 0 + 1 + 2 + 3 in each half of `n`.
    assert_eq!(
        t_lines(&text),
        [
            "T 0000 00060006",
            "T 0039 00060006",
            "T 0072 00060006",
            "T 00ab 00060006"
        ],
        "{text}"
    );
}

/// §8.10: a loop counter that is a class property is stepped as one, though
/// the module has a variable of that name: its `i++` added to the module's
/// variable, and the loop never ended.
#[test]
fn a_class_property_loop_counter_leaves_a_module_variable_alone() {
    let src = r#"module top;
  int i;
  logic [15:0] v, w;
  class C;
    int i, c;
    task part(int b);
      for (i = 0; i < 100; i++) begin
        v[7:0] = 8'(i + b);
        c = c + 1;
      end
    endtask
    task whole(int b);
      for (i = 0; i < 90; i++) begin
        w = 16'(i + b);
        c = c + 1;
      end
    endtask
  endclass
  C o;
  initial begin
    o = new;
    i = 5;
    v = 0;
    for (int k = 0; k < 40; k++) begin
      #1 o.part(k);
      if (o.i != 100) $display("T part %0d", o.i);
      o.whole(k);
    end
    $display("T i=%0d o.i=%0d v=%h w=%h c=%0d", i, o.i, v, w, o.c);
    $finish;
  end
endmodule
"#;
    let text = run_profiled("property", src);
    // v = 99 + 39, w = 89 + 39, c = 40 * (100 + 90).
    assert_eq!(
        t_lines(&text),
        ["T i=5 o.i=90 v=008a w=0080 c=7600"],
        "{text}"
    );
}

fn t_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("T ")).collect()
}

/// Run `src` with the timing profile on; its output and error text. Fails if
/// it does not finish within a minute.
fn run_profiled(name: &str, src: &str) -> String {
    let dir = std::env::temp_dir().join(format!(
        "xezim_loop_range_store_{name}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tb.sv");
    std::fs::write(&path, src).unwrap();
    let log = dir.join("log");
    let to_log = std::fs::File::create(&log).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "--sv", "--no-cache"])
        .arg(&path)
        .env("XEZIM_PROFILE_TIMING", "1")
        .stdout(to_log.try_clone().unwrap())
        .stderr(to_log)
        .spawn()
        .expect("run xezim");
    let start = Instant::now();
    let finished = loop {
        if child.try_wait().unwrap().is_some() {
            break true;
        }
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = child.wait();
            break false;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let text = String::from_utf8_lossy(&std::fs::read(&log).unwrap()).to_string();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(finished, "{name}: the run did not finish:\n{text}");
    text
}
