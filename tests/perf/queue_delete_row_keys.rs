//! IEEE 1800-2023 §7.10.2.3, §7.5.3: `delete()` on a queue looks only at the
//! queue's own rows, not at every variable of the design. Two bus checkers,
//! each next to 2,000 declared variables of padding, empty a queue of
//! structs and a queue of ints with `delete()` at each of 100 clock edges of
//! reset, as a protocol checker's reset branch does: 400 deletes. The
//! `row_clear_keys` profile counter (`XEZIM_PROFILE_TIMING=1`) counts the
//! table keys the deletes visited; a scan of the declared-type table made it
//! grow by the size of the design per delete, more than 800,000 in all. The
//! `T|` line is Verilator 5.054's.
use std::process::Command;

const DESIGN: &str = r#"
module top;
  logic clk = 0, rst_n = 0;
  always #5 clk = ~clk;
  for (genvar i = 0; i < 500; i++) begin : pad
    logic [7:0] a, b, c, d;
  end
  for (genvar i = 0; i < 2; i++) begin : chk
    typedef struct {
      logic [3:0] id;
      logic [7:0] len;
    } info_t;
    info_t       aw_q [$];
    int unsigned len_q [$];
    int unsigned n = 0;
    always @(posedge clk) begin
      if (rst_n !== 1'b1) begin
        aw_q.delete();
        len_q.delete();
      end else begin
        aw_q.push_back('{id: 4'(n), len: 8'(n)});
        len_q.push_back(n);
      end
      n++;
    end
  end
  initial begin
    #1000 rst_n = 1;
    #200;
    $display("T| %0d %0d %0d %0d %0d %0d", chk[0].aw_q.size(), chk[1].len_q.size(),
             chk[0].aw_q[0].len, chk[1].aw_q[19].id, chk[0].len_q[19], chk[1].n);
    $finish;
  end
endmodule
"#;

#[test]
fn queue_delete_visits_only_its_rows() {
    let dir = std::env::temp_dir().join(format!("xezim_row_clear_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, DESIGN).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "top",
            path.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_PROFILE_TIMING", "1")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    assert!(text.contains("T| 20 20 100 7 119 120"), "{text}");
    let keys: u64 = text
        .lines()
        .find_map(|l| l.strip_prefix("[PROF] row_clear_keys="))
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or_else(|| panic!("missing the row_clear_keys counter:\n{text}"));
    // A handful of collection-table keys per delete, not the 2,000 and more
    // declared variables.
    assert!(keys <= 400 * 10, "row_clear_keys={keys}");
}
