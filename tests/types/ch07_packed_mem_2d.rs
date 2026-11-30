//! IEEE 1800-2023 §7.4.2, §10.6.2, §21.7: two- and more-dimensional unpacked
//! arrays held in packed memory read, write, force and dump like arrays with
//! named elements. `XEZIM_PACKED_MEM_MIN_CELLS=256` puts the arrays of these
//! tests, which are smaller than the default floor, into packed memory.

use std::path::PathBuf;

fn run_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xezim_pm2d_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_packed(dir: &PathBuf, src: &str, extra: &[&str]) -> String {
    std::fs::write(dir.join("test.sv"), src).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(dir)
        .env("XEZIM_PACKED_MEM_MIN_CELLS", "256")
        .env("XEZIM_MEM_CENSUS", "1")
        .arg("--no-cache")
        .args(extra)
        .arg("test.sv")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("[PACKED-MEM]"),
        "no array is in packed memory:\n{stderr}"
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn sim_lines(tag: &str, src: &str) -> Vec<String> {
    let dir = run_dir(tag);
    let out = run_packed(&dir, src, &[]);
    let _ = std::fs::remove_dir_all(&dir);
    out.lines().map(str::to_string).collect()
}

fn assert_has(out: &[String], expected: &str) {
    assert!(
        out.iter().any(|l| l == expected),
        "missing {expected:?} in {out:?}"
    );
}

/// §7.4.2: an element of a 2-D packed-memory array read and written in a
/// compiled clocked block addresses its own cell, with constant and dynamic
/// indices; a 3-D one keeps working as before.
#[test]
fn clocked_blocks_address_2d_packed_memory_elements() {
    let out = sim_lines(
        "clocked",
        r#"
module top;
  bit [7:0] cube [8][8][8];
  logic [7:0] lc [8][8][8];
  int arr2 [64][64];
  logic [15:0] l2 [16][32];
  logic clk = 0;
  int cyc = 0;
  logic [31:0] a1 = 0, a2 = 0, a3 = 0, a4 = 0;
  always #1 clk = ~clk;
  always @(posedge clk) a4 <= a4 ^ arr2[1][3];
  always @(posedge clk) begin
    a1 <= a1 + cube[cyc % 8][(cyc + 1) % 8][2];
    a2 <= a2 + cube[1][2][3] + lc[cyc % 8][1][1];
    cube[cyc % 8][3][(cyc + 2) % 8] <= cube[cyc % 8][3][(cyc + 2) % 8] + 1;
    arr2[cyc % 64][5] <= arr2[cyc % 64][5] + 3;
    l2[cyc % 16][cyc % 32] = l2[cyc % 16][cyc % 32] ^ 16'h1;
    a3 <= a3 + arr2[(cyc + 63) % 64][5] + l2[2][3];
    cyc <= cyc + 1;
    if (cyc == 50) begin
      $display("N %h %h %h %h %h %h %h", a1, a2, a3, a4, cube[3][3][5], arr2[10][5], l2[2][2]);
      $finish;
    end
  end
  initial begin
    foreach (cube[i, j, k]) cube[i][j][k] = i + j + k;
    foreach (lc[i, j, k]) lc[i][j][k] = i * j;
    foreach (arr2[i, j]) arr2[i][j] = i ^ j;
    foreach (l2[i, j]) l2[i][j] = i * 32 + j;
  end
endmodule
"#,
    );
    assert_has(
        &out,
        "N 000001b8 000001d5 00001280 00000000 11 00000012 0042",
    );
}

/// §10.6.2: a forced element of a 2-D packed-memory array keeps its forced
/// value against blocking and nonblocking writes until it is released.
#[test]
fn force_holds_2d_packed_memory_element() {
    let out = sim_lines(
        "force",
        r#"
module top;
  logic [7:0] m1 [300];
  logic [7:0] m2 [16][16];
  int i = 2, j = 3;
  logic clk = 0;
  always #1 clk = ~clk;
  always @(posedge clk) begin m1[i] <= m1[i] + 1; m2[i][j] <= m2[i][j] + 1; end
  initial begin
    foreach (m1[a]) m1[a] = a;
    foreach (m2[a, b]) m2[a][b] = a * 16 + b;
    force m1[2] = 8'h77; force m2[2][3] = 8'h66;
    #2.5 $display("F %h %h", m1[2], m2[2][3]);
    m1[2] = 0; m2[2][3] = 0;
    $display("FB %h %h", m1[2], m2[2][3]);
    release m1[2]; release m2[2][3];
    #2 $display("R %h %h", m1[2], m2[2][3]);
    $finish;
  end
endmodule
"#,
    );
    assert_has(&out, "F 77 66");
    assert_has(&out, "FB 77 66");
    assert_has(&out, "R 78 67");
}

/// §21.7.2.1: a VCD declares each element of a packed-memory array, 1-D and
/// 2-D, at the element width, and records its value changes.
#[test]
fn vcd_dumps_packed_memory_elements_at_their_width() {
    let dir = run_dir("vcd");
    let source = r#"
module top;
  logic [15:0] mem [0:299];
  int g2 [20][16];
  logic [95:0] wd [0:299];
  initial begin
    $dumpfile("w.vcd"); $dumpvars(0, top);
    #1 mem[3] = 16'h1234; g2[2][5] = 7; wd[7] = 96'h1;
    #1 $finish;
  end
endmodule
"#;
    run_packed(&dir, source, &["--wave"]);
    let text = std::fs::read_to_string(dir.join("w.vcd")).unwrap();
    let code_of = |name: &str, width: u32| -> String {
        let line = text
            .lines()
            .find(|l| l.starts_with("$var") && l.split_whitespace().nth(4) == Some(name))
            .unwrap_or_else(|| panic!("no $var for {name}:\n{text}"));
        let f: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(f[2], width.to_string(), "width of {name}: {line}");
        f[3].to_string()
    };
    let mem3 = code_of("mem[3]", 16);
    let g25 = code_of("g2[2][5]", 32);
    code_of("g2[19][15]", 32);
    let wd7 = code_of("wd[7]", 96);
    let after = text.split_once("\n#1\n").expect("time 1 records").1;
    assert!(
        after.contains(&format!("b1001000110100 {mem3}\n")),
        "{after}"
    );
    assert!(after.contains(&format!("b111 {g25}\n")), "{after}");
    assert!(after.contains(&format!("b1 {wd7}\n")), "{after}");
    let _ = std::fs::remove_dir_all(&dir);
}
