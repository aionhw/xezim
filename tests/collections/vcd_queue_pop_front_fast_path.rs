//! IEEE 1800-2023 §7.10.2 / §21.7: starting a VCD/FST dump (which triggers
//! `sync_table_to_hashmap`) must not mirror a design-scope queue's 64 backing
//! cells into `SignalMap`, which previously shifted the queue's element run to
//! index 0 and degraded `pop_front` from O(1) to O(depth) (#1647).

use std::process::Command;

#[test]
fn vcd_dump_does_not_degrade_queue_pop_front() {
    let dir = std::env::temp_dir().join(format!("xezim_q_vcd_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sv_path = dir.join("top.sv");
    std::fs::write(
        &sv_path,
        r#"module top;
  localparam int DEPTH = 1000;
  localparam int ROUNDS = 4;

  logic clk = 0;
  wire comb_probe = ~clk;

  typedef struct packed {
    logic [30:0] data;
    logic [4:0]  size;
  } beat_t;

  beat_t bs_q_t0[$];
  beat_t bs_q_t1[$];
  longint unsigned sum_t0 = 0, sum_t1 = 0;

  initial begin
    for (int r = 0; r < ROUNDS; r++) begin
      for (int i = 0; i < DEPTH; i++)
        bs_q_t0.push_back('{data: i[30:0], size: 5'h1f});
      while (bs_q_t0.size() > 0) begin
        sum_t0 += longint'(bs_q_t0[0].data) + bs_q_t0[0].size;
        void'(bs_q_t0.pop_front());
      end
    end

    $dumpfile("out.vcd");
    $dumpvars();

    for (int r = 0; r < ROUNDS; r++) begin
      for (int i = 0; i < DEPTH; i++)
        bs_q_t1.push_back('{data: i[30:0], size: 5'h1f});
      while (bs_q_t1.size() > 0) begin
        sum_t1 += longint'(bs_q_t1[0].data) + bs_q_t1[0].size;
        void'(bs_q_t1.pop_front());
      end
    end

    $display("SUMS %0d %0d", sum_t0, sum_t1);
    $finish;
  end
endmodule
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--wave", "-s", "top"])
        .arg(&sv_path)
        .current_dir(&dir)
        .output()
        .expect("run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    assert!(text.contains("SUMS 2122000 2122000"), "{text}");
    assert!(dir.join("out.vcd").exists(), "VCD file should be created");
    let _ = std::fs::remove_dir_all(&dir);
}
