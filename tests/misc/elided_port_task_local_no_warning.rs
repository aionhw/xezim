//! §13.3, §23.3.3: an unobserved input port `i` of one module may be left
//! out, which does not touch a variable `i` declared in a task elsewhere:
//! there the name is the task's local. The name lookup in the task fell
//! through to the elided port and printed a warning that results depending
//! on it may be wrong, though the task read its own local.
use std::path::PathBuf;
use std::process::Command;

#[test]
fn task_local_named_like_an_elided_port_gets_no_warning() {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("xezim_elided_local_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("t.sv");
    std::fs::write(
        &path,
        r#"
module sync(input wire clk, input wire i, output wire o);
  assign o = 1'b0;
endmodule
module top;
  reg clk = 0; wire o;
  sync s(.clk(clk), .i(clk), .o(o));
  int hits;
  task automatic count(input int k);
    for (int i = 0; i < 4; i++)
      if (i != k) hits++;
  endtask
  initial begin
    hits = 0;
    count(1);
    $display("T|hits=%0d", hits);
  end
endmodule
"#,
    )
    .expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "--no-cache", "-s", "top"])
        .arg(&path)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stdout.contains("T|hits=3"), "{stdout}");
    let all = format!("{stdout}{stderr}");
    assert!(!all.contains("left out as unobserved"), "{all}");
}
