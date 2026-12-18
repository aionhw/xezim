//! §23.3.1, §27.5: with a top chosen by `-s`, a module the top does not
//! reach is not elaborated, so neither is any conditional generate branch of
//! it. A branch that is legal only under an instantiation's overrides
//! (`if (EnFull) ... r.key` with `EnFull = 0` from a wrapper outside the
//! hierarchy, or from no instance at all) was still checked against the
//! parameter defaults, and the run stopped with "'key' is not a member of
//! the struct or union".
use std::path::PathBuf;
use std::process::Command;

fn run(tag: &str, src: &str) -> (bool, String, String) {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("xezim_outside_top_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("t.sv");
    std::fs::write(&path, src).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "--no-cache", "-s", "top"])
        .arg(&path)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn generate_branch_of_a_module_outside_the_top_is_not_checked() {
    let (ok, stdout, stderr) = run(
        "unused",
        r#"
typedef struct packed { logic [31:0] q; } reg2hw_t;
module m #(parameter bit EnFull = 1) (input logic clk);
  reg2hw_t r;
  logic [31:0] k;
  if (EnFull) begin : g
    assign k = r.key;
  end else begin : n
    assign k = '0;
  end
endmodule
module wrap (input logic clk);
  m #(.EnFull(0)) u (.clk);
endmodule
module top;
  initial $display("T|ok");
endmodule
"#,
    );
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("T|ok"), "{stdout}");
}

#[test]
fn generate_branch_under_the_top_is_still_checked() {
    let (ok, stdout, stderr) = run(
        "used",
        r#"
typedef struct packed { logic [31:0] q; } reg2hw_t;
module m #(parameter bit EnFull = 1) (input logic clk);
  reg2hw_t r;
  logic [31:0] k;
  if (EnFull) begin : g
    assign k = r.key;
  end
endmodule
module top;
  logic clk;
  m u (.clk);
endmodule
"#,
    );
    assert!(!ok, "stdout:\n{stdout}");
    assert!(
        format!("{stdout}{stderr}").contains("'key' is not a member of the struct or union"),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
}
