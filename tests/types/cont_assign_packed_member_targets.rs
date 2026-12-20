//! IEEE 1800-2023 §7.2.1, §10.3: a continuous assignment to a member of a
//! packed struct drives that member's bits of the struct, at any nesting
//! depth, with or without a delay, and through a select of the member.
//!
//! A member has no signal of its own. A nested target (`assign s.r.resp = v;`)
//! and every delayed one (`assign #1 s.resp = v;`) missed the container lookup,
//! and the interpreted write then resolved the target by its last name segment:
//! it drove a same-named signal of the top module and left the member at x. A
//! delayed target that selects bits of a member was dropped.
//!
//! Most cases therefore give the top module signals named like the members,
//! which must keep their initial values. The expected values were checked on
//! other simulators.

use std::path::PathBuf;
use std::process::Command;

fn run(tag: &str, src: &str) -> Vec<String> {
    let d: PathBuf = std::env::temp_dir().join(format!(
        "xezim_member_targets_{}_{}",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&d)
        .args(["-s", "tb", "tb.sv"])
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&d);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<String> = stdout
        .lines()
        .filter_map(|l| l.trim().strip_prefix("R|").map(str::to_string))
        .collect();
    assert!(
        !lines.is_empty(),
        "{tag}: no output\n{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    lines
}

/// Types and top-level namesakes shared by the cases.
const HEAD: &str = r#"
module tb;
  typedef logic [3:0] nib_t;
  typedef struct packed { logic [1:0] resp; logic v; } r_t;
  typedef struct packed {
    logic q; r_t r; nib_t n; logic [0:3] up; logic [1:0][2:0] m;
  } s_t;
  logic [1:0] a = 1;
  logic [1:0] resp = 2; logic v = 0, q = 1; nib_t n = 5;
  logic [0:3] up = 9; logic [1:0][2:0] m = 6'o25;
  function automatic string names();
    return $sformatf("%b %b %b %h %b %o", resp, v, q, n, up, m);
  endfunction
"#;
const NAMES: &str = "10 0 1 5 1001 25";

#[test]
fn nested_member_undelayed() {
    let src = format!(
        "{HEAD}{}",
        r#"
  s_t s;
  function automatic logic [1:0] inc(input logic [1:0] x); return x + 2'd1; endfunction
  assign s.r.resp = inc(a);
  assign {s.q, s.r.v} = {a[0], a[1]};
  assign s.n = a + 4'd3;
  assign s.up = {2{a}};
  assign s.m[1] = a;
  assign s.m[0] = 3'd7;
  initial begin
    #1 $display("R|%b", s);
    a = 2;
    #1 $display("R|%b", s);
    $display("R|%s", names());
  end
endmodule
"#
    );
    assert_eq!(
        run("undelayed", &src),
        ["110001000101001111", "011101011010010111", NAMES]
    );
}

#[test]
fn delayed_members() {
    let src = format!(
        "{HEAD}{}",
        r#"
  s_t s;
  assign #1 s.q = 1'b0;
  assign #1 s.r.resp = a;
  assign #2 s.r.v = 1'b1;
  assign #1 s.n = 4'hA;
  assign #1 s.up = 4'b1000;
  assign #1 s.m = 6'o71;
  initial begin
    #10 $display("R|%b", s);
    a = 2;
    #0 $display("R|%b", s);
    #2 $display("R|%b", s);
    $display("R|%s", names());
  end
endmodule
"#
    );
    assert_eq!(
        run("delayed", &src),
        [
            "001110101000111001",
            "001110101000111001",
            "010110101000111001",
            NAMES
        ]
    );
}

#[test]
fn delayed_member_selects() {
    let src = format!(
        "{HEAD}{}",
        r#"
  s_t s;
  assign s.q = 0;
  assign s.r.v = 0;
  assign #1 s.r.resp[0] = a[0];
  assign #1 s.r.resp[1] = a[1];
  assign #1 s.n[3:1] = 3'b101;
  assign #1 s.n[0] = 1'b1;
  assign #1 s.up[0] = 1'b1;
  assign #1 s.up[1:3] = 3'b001;
  assign #1 s.m[1] = 3'd6;
  assign #1 s.m[0][2:1] = 2'd1;
  assign #1 s.m[0][0] = 1'b1;
  initial begin
    #10 $display("R|%b", s);
    a = 2;
    #2 $display("R|%b", s);
    $display("R|%s", names());
  end
endmodule
"#
    );
    assert_eq!(
        run("selects", &src),
        ["001010111001110011", "010010111001110011", NAMES]
    );
}

/// A member with no declared range of its own is selected as a vector.
#[test]
fn delayed_selects_of_struct_enum_and_atom_members() {
    let src = r#"
module tb;
  typedef enum logic [2:0] {A = 0, B = 5} e_t;
  typedef struct packed { logic [1:0] x; logic y; } r_t;
  typedef struct packed { r_t r; e_t e; byte b; } s_t;
  s_t u, d;
  assign u.r[1] = 1;     assign u.r[0] = 0;     assign u.r[2] = 1;
  assign u.b[3:0] = 4;   assign u.b[7:4] = 9;   assign u.e = B;
  assign #1 d.r[1] = 1;  assign #1 d.r[0] = 0;  assign #1 d.r[2] = 1;
  assign #1 d.b[3:0] = 4; assign #1 d.b[7:4] = 9; assign #1 d.e = B;
  initial #5 $display("R|%b %b", u, d);
endmodule
"#;
    assert_eq!(run("no_range", src), ["11010110010100 11010110010100"]);
}

/// A select of a member that is an array of a typedef, struct or enum names an
/// element first, and only then bits of that element.
#[test]
fn delayed_selects_of_packed_array_members() {
    let src = r#"
module tb;
  typedef logic [3:0] nib_t;
  typedef enum logic [0:2] {A = 0, B = 4} e_t;
  typedef struct packed { logic [1:0] x; logic y; } r_t;
  typedef r_t [0:1] rr_t;
  typedef struct packed { nib_t [1:0] n; r_t [1:0] r; rr_t rr; e_t [1:0] e; } s_t;
  s_t d;
  assign #1 d.n[1] = 4'h6;       assign #1 d.n[0][3:2] = 2'd1;  assign #1 d.n[0][1:0] = 2'd2;
  assign #1 d.r[1] = 3'd3;       assign #1 d.r[0][2] = 1'b1;    assign #1 d.r[0][1:0] = 2'd1;
  assign #1 d.rr[1] = 3'd6;      assign #1 d.rr[0] = 3'd1;
  assign #1 d.e[1] = B;          assign #1 d.e[0][0] = 1'b0;    assign #1 d.e[0][1:2] = 2'd1;
  initial #5 $display("R|%b_%b_%b_%b", d.n, d.r, d.rr, d.e);
endmodule
"#;
    assert_eq!(run("arrays", src), ["01100110_011101_001110_100001"]);
}

/// Ranges that depend on an instance's own parameters, under a top module with
/// a different parameter of the same name.
#[test]
fn delayed_selects_in_parameterized_instances() {
    let src = r#"
module child #(parameter W = 4, parameter H = 7) (input logic a, output logic [12:0] o);
  typedef logic [W-1:0] w_t;
  typedef struct packed { logic [W-1:0] f; logic v; w_t [1:0] g; } s_t;
  s_t s;
  assign #1 s.f[0] = a; assign #1 s.f[W-1:1] = '1; assign #1 s.v = 0;
  assign #1 s.g[1] = 'h1; assign #1 s.g[0][0] = a; assign #1 s.g[0][W-1:1] = '0;
  assign o = s;
endmodule
module tb;
  parameter W = 2; logic a = 1; wire [12:0] o, p;
  child #(.W(4)) c(.a(a), .o(o));
  child #(.W(3)) d(.a(a), .o(p));
  initial begin #5 $display("R|%b %b", o, p); a = 0; #5 $display("R|%b %b", o, p); end
endmodule
"#;
    assert_eq!(
        run("params", src),
        ["1111000010001 0001110001001", "1110000010000 0001100001000"]
    );
}

/// The top module has a plain vector with the name of the child's struct.
#[test]
fn container_named_like_a_top_level_signal() {
    let src = r#"
// container-name clash: top has a plain vector `s`, the child a struct `s`
module child(input logic [1:0] a, output logic [3:0] o);
  typedef struct packed { logic [1:0] resp; logic v; } r_t;
  typedef struct packed { logic q; r_t r; } s_t;
  s_t s;
  function automatic logic [1:0] same(input logic [1:0] x); return x; endfunction
  assign s.r.resp = same(a); assign s.r.v = 1'b1; assign s.q = 1'b0;
  assign o = s;
endmodule
module tb;
  logic [1:0] a = 1; logic [3:0] s = 4'hA; wire [3:0] o;
  child c(.a(a), .o(o));
  initial begin #2 $display("R|%b %b", o, s); a = 2; #2 $display("R|%b %b", o, s); end
endmodule
"#;
    assert_eq!(run("container", src), ["0011 1010", "0101 1010"]);
}

/// The same inside an instance, where the target's path starts with the
/// instance name.
#[test]
fn nested_member_in_an_instance() {
    let src = r#"
module child(input logic [1:0] a, output logic [7:0] o, output logic [3:0] p);
  typedef struct packed { logic [1:0] resp; logic v; } r_t;
  typedef struct packed { logic q; r_t r; } s_t;
  s_t m0, m1, m2;
  assign m0.r.resp = a;     assign m0.r.v = 1'b1;     assign m0.q = 1'b0;
  assign #1 m1.r.resp = ~a; assign #1 m1.r.v = 1'b1;  assign #1 m1.q = 1'b0;
  assign o = {m0, m1};
  assign #1 m2.r.resp[0] = a[1]; assign #1 m2.r.resp[1] = a[0];
  assign #1 m2.r.v = 1'b0;  assign #1 m2.q = 1'b1;
  assign p = m2;
endmodule
module tb;
  logic [1:0] a = 1, resp = 2; logic v = 0, q = 1; wire [7:0] o; wire [3:0] p;
  child c(.a(a), .o(o), .p(p));
  initial begin
    #10 $display("R|%b %b", o, p);
    a = 2;
    #0 $display("R|%b %b", o, p);
    #2 $display("R|%b %b", o, p);
    $display("R|%b %b %b", resp, v, q);
  end
endmodule
"#;
    assert_eq!(
        run("instance", src),
        ["00110101 1100", "01010101 1100", "01010011 1010", "10 0 1"]
    );
}

/// §11.5.1: a select partly outside the member writes the bits inside it, and
/// one that is wholly outside or has an unknown index writes nothing. A packed
/// struct of one bit can be selected as `[0]` (§7.2.1).
#[test]
fn delayed_selects_at_the_edges_of_a_member() {
    let src = r#"
module tb;
  typedef struct packed { logic b; } one_t;
  typedef struct packed { one_t r; logic [3:0] f; logic [0:3] g; logic [1:0][3:0] m; } s_t;
  s_t d, x, y;
  logic [2:0] k = 1; logic [1:0] j = 'x; logic [3:0] v = 4'b1011;
  assign #1 d.r[0] = v[0];
  assign #1 d.f[k +: 4] = v;
  assign #1 d.g[k +: 4] = v;
  assign #1 d.m[k[0]][3 -: 2] = v[1:0];
  assign #1 x.f[j] = 1'b1;
  assign #1 x.g[2 +: 4] = v;
  assign #1 x.f[7:6] = v[1:0];
  assign #1 x.m[2][1:0] = v[1:0];
  assign #1 y.f[2 +: 4] = v;
  assign #1 y.g[3 -: 6] = {v[1:0], v};
  assign #1 y.f[1 -: 4] = v;
  assign #1 {y.m[1][2 +: 4], y.r[0]} = {v, 1'b0};
  initial begin
    #3 $display("R|%b_%b_%b_%b", d.r, d.f, d.g, d.m);
    $display("R|%b_%b_%b_%b", x.r, x.f, x.g, x.m);
    $display("R|%b_%b_%b_%b", y.r, y.f, y.g, y.m);
    v = 4'b0110; #3 $display("R|%b_%b_%b_%b", d.r, d.f, d.g, d.m);
    $display("R|%b_%b_%b_%b", x.r, x.f, x.g, x.m);
    $display("R|%b_%b_%b_%b", y.r, y.f, y.g, y.m);
  end
endmodule
"#;
    assert_eq!(
        run("edges", src),
        [
            "1_011x_x101_11xxxxxx",
            "x_xxxx_xx10_xxxxxxxx",
            "0_1110_1011_11xxxxxx",
            "0_110x_x011_10xxxxxx",
            "x_xxxx_xx01_xxxxxxxx",
            "0_1001_0110_10xxxxxx",
        ]
    );
}
