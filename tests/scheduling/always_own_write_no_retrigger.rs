//! §9.4.2: an event control sees only the changes that happen while its
//! process waits on it. An edge-triggered `always @(...)` block that writes a
//! signal of its own event list with a blocking assignment was running, not
//! waiting, when the change happened, so the write must not wake it again.
//! Other blocks waiting on that signal still wake (§9.2), and a write made
//! by such a block wakes the first block again.

use xezim::simulate;

fn lines(src: &str, max_time: u64) -> Vec<String> {
    simulate(src, max_time)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

/// `n` goes x -> 0 -> 1 inside the block at t=1: one run per change of `d`.
#[test]
fn own_blocking_write_does_not_rerun_block() {
    let src = r#"
module selftrig;
reg [7:0] d;
reg [3:0] n;
always @(d or n) begin
  n = 0;
  n = n + 1;
  $display("%0t run d=%0d n=%0d", $time, d, n);
end
initial begin
  #1 d = 3;
  #1 d = 4;
  #1 $finish;
end
endmodule
"#;
    assert_eq!(lines(src, 100), ["1 run d=3 n=1", "2 run d=4 n=1"]);
}

/// A writes `n`, which B waits on; B writes `m`, which A waits on. A must
/// not rerun on its own `n`, but must rerun on B's `m`. A block that
/// increments its only event-list signal runs once per outside change
/// instead of looping.
#[test]
fn write_by_another_block_still_wakes_writer() {
    let src = r#"
module t;
reg [3:0] d, n, m, k;
integer ca = 0, cb = 0, cc = 0;
always @(d or n or m) begin
  ca = ca + 1;
  n = d + 1;
  $display("%0t A d=%0d n=%0d m=%0d", $time, d, n, m);
end
always @(n) begin
  cb = cb + 1;
  m = n + 1;
  $display("%0t B n=%0d m=%0d", $time, n, m);
end
always @(k) begin cc = cc + 1; k = k + 1; end
initial begin
  #1 d = 3;
  #1 d = 4;
  #1 k = 0;
  #1 $display("ca=%0d cb=%0d cc=%0d k=%0d", ca, cb, cc, k);
  $finish;
end
endmodule
"#;
    assert_eq!(
        lines(src, 100),
        [
            "1 A d=3 n=4 m=x",
            "1 B n=4 m=5",
            "1 A d=3 n=4 m=5",
            "2 A d=4 n=5 m=5",
            "2 B n=5 m=6",
            "2 A d=4 n=5 m=6",
            "ca=4 cb=2 cc=1 k=1",
        ]
    );
}
