//! §23.6, §23.9: a hierarchical name such as `u.q` does not change where the
//! next simple name is looked up. After the top module read or wrote through
//! instance `u`, a write to a member of its own packed struct `a` used or
//! changed `u.a` when the instance declares one.
//!
//! The reference simulator prints the expected values.
use std::process::Command;

/// Clocked writes of bits 4 to 7, while the instance sets bits 0 to 3 of its
/// own variables: with a value that reads the instance or not, delayed, after
/// an event control, in a part-select, from a task, and blocking.
const CLOCKED: &str = r#"
typedef struct packed { logic [3:0] lo; logic [7:0] f; } t_t;
module sub(input logic clk);
  t_t a = 0, b = 0, c = 0, d = 0, e = 0, g = 0, h = 0, m = 0;
  logic [7:0] q = 8'hff;
  int k = 0;
  always @(posedge clk) begin
    a.f[k] <= 1'b1; b.f[k] <= 1'b1; c.f[k] <= 1'b1; d.f[k] <= 1'b1;
    e.f[k] <= 1'b1; g.f[k] <= 1'b1; h.f[k] <= 1'b1; m.f[k] <= 1'b1;
    k <= k + 1;
  end
endmodule
module top;
  logic clk = 0;
  t_t a = 0, b = 0, c = 0, d = 0, e = 0, g = 0, h = 0, m = 0;
  int j = 4;
  sub u(.clk);
  task automatic t(input int i); g.f[i] <= #1 u.q[i]; endtask
  always @(posedge clk) begin
    a.f[j] <= 1'b1;
    b.f[j] <= u.q[j];
    c.f[j] <= #1 u.q[j];
    d.f[j] <= @(negedge clk) u.q[j];
    e.f[j +: 1] <= #1 u.q[j +: 1];
    t(j);
    h.f[j] = u.q[j];
    m.f <= #1 m.f | (u.q & (8'd1 << j));
    j <= j + 1;
  end
  initial begin
    repeat (4) begin #5 clk = 1; #5 clk = 0; end
    #5 $display("T|top %h %h %h %h %h %h %h %h", a, b, c, d, e, g, h, m);
    $display("T|sub %h %h %h %h %h %h %h %h", u.a, u.b, u.c, u.d, u.e, u.g, u.h, u.m);
    $finish;
  end
endmodule
"#;

/// The same in one process, blocking and nonblocking, with writes into the
/// instance in between.
const PROCESS: &str = r#"
typedef struct packed { logic [3:0] lo; logic [7:0] f; } t_t;
module sub;
  t_t a = 1, b = 1, c = 1, d = 1, e = 1;
  logic [7:0] q = 8'hff;
endmodule
module top;
  t_t a = 0, b = 0, c = 0, d = 0, e = 0;
  logic y;
  sub u();
  initial begin
    fork
      for (int i = 4; i < 8; i++) begin
        #1 a.f[i] = u.q[i];
        y = u.q[1];
        b.f[i] = 1'b1;
        c.f[i] <= u.q[i];
        d.f[i] <= #1 u.q[i];
        u.e.lo[i-4] <= 1'b1;
        e.f[i] <= y;
      end
    join
    #5 $display("T|top %h %h %h %h %h", a, b, c, d, e);
    $display("T|sub %h %h %h %h %h", u.a, u.b, u.c, u.d, u.e);
    $finish;
  end
endmodule
"#;

fn check(tag: &str, design: &str, expected: [&str; 2]) {
    for mode in [
        &[][..],
        &[("XEZIM_COMPILE_METHODS", "0")][..],
        &[("XEZIM_TWO_STATE", "0")][..],
    ] {
        let dir = std::env::temp_dir().join(format!(
            "xezim_lookup_keeps_scope_{tag}_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temporary directory");
        std::fs::write(dir.join("design.sv"), design).expect("write design");
        let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["--no-cache", "-s", "top", "design.sv"])
            .current_dir(&dir)
            .envs(mode.iter().copied())
            .output()
            .expect("run xezim");
        let _ = std::fs::remove_dir_all(&dir);
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{mode:?}\n{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
        assert_eq!(lines, expected, "{mode:?}\n{text}");
    }
}

#[test]
fn clocked_writes_reach_the_top_modules_own_struct() {
    check(
        "clocked",
        CLOCKED,
        [
            "T|top 0f0 0f0 0f0 0f0 0f0 0f0 0f0 0f0",
            "T|sub 00f 00f 00f 00f 00f 00f 00f 00f",
        ],
    );
}

#[test]
fn writes_in_a_process_reach_the_top_modules_own_struct() {
    check(
        "process",
        PROCESS,
        [
            "T|top 0f0 0f0 0f0 0f0 0f0",
            "T|sub 001 001 001 001 f01",
        ],
    );
}
