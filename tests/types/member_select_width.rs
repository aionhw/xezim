//! §7.4.1, §11.6.1: a part-select of a member of an array element
//! (`v.m[1].nx[0+:1]` on `logic [2:0][1:0] nx`) is as wide as the elements it
//! selects. The right-hand side was evaluated at the number of labels, so
//! `a + b` lost the carry into the top bit, and in a concatenation the select
//! took bits of its neighbor.

use std::process::Command;

/// Verilator's values, but for `i`: it runs `i++` twice.
#[test]
fn part_selects_of_element_members_keep_the_carry() {
    let dir = std::env::temp_dir().join(format!("xezim_member_select_width_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tb.sv");
    let src = r#"typedef struct packed { logic [3:0] we; logic [2:0][1:0] nx; logic [1:0][1:0][1:0] tw; logic [0:3] up; } f_t;
typedef struct packed { f_t [1:0] m; } in_t;
module tb;
  in_t v, w; f_t [1:0] p; f_t u [2], q[$], aa[int];
  wire in_t n, f; logic [2:0] y; wire [2:0] z;
  logic a = 1, b = 1; int i = 0;
  assign n.m[1].nx[0+:1] = a + b;
  assign {n.m[0].nx[1+:1], z} = {a, 3'b111} + 1'b1;
  assign f = '0;
  in_t c; logic [2:0] k; logic clk = 0; in_t r = '0;
  always_comb begin c = '0; c.m[1].nx[0+:1] = a + b; {c.m[0].tw[1][1-:1], k} = {a, 3'b111} + 1'b1; end
  always @(posedge clk) r.m[1].nx[1:0] <= {a, a, a} + 1'b1;
  initial begin
    v = '0; w = '0; p = '0; u = '{default: '0}; q = '{'0, '0}; aa[1] = '0;
    v.m[1].nx[0+:1] = a + b;
    {v.m[0].nx[2-:2], y} = {1'b0, a, a, a, 3'b111} + 1'b1;
    w.m[1].tw[1][0+:1] = a + b;
    w.m[0].nx[1:0] <= {a, a, a} + 1'b1;
    p[1].nx[1+:1] = a + b; p[0].up[0:1] = a + b;
    u[1].nx[1:0] = {a, a, a} + 1'b1; q[1].nx[1:0] = {a, a, a} + 1'b1; aa[1].nx[1:0] = {a, a, a} + 1'b1;
    force f.m[1].nx[0+:1] = a + b;
    p[i++].nx[0+:1] = a + b;
    clk = 1;
    #1 $display("T|v %h %h", v, y);
    $display("T|w %h", w);
    $display("T|p %h i=%0d", p, i);
    $display("T|u %h %h %h", u[1], q[1], aa[1]);
    $display("T|n %b %b %b", n.m[1].nx[0], n.m[0].nx[1], z);
    $display("T|f %h", f);
    $display("T|c %h %h %h", c, k, r);
  end
endmodule
"#;
    std::fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "tb", path.to_str().unwrap(), "--no-cache"])
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout);
    let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
    assert_eq!(
        got,
        [
            "T|v 00800020000 0",
            "T|w 00080008000",
            "T|p 02000002008 i=1",
            "T|u 008000 008000 008000",
            "T|n 10 10 000",
            "T|f 00800000000",
            "T|c 00800000800 0 02000000000",
        ],
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
