//! §10.6.2, §7.4.1, §7.4.5: a force of a select of a member below an
//! element of a packed array member (`v.m[1].nx[0]`, `v.m` an array of
//! packed structs) holds the bits the select names in the member's declared
//! range, and its release gives them back to the driver. No dimensions are
//! recorded for such a member, so the select's labels were read as bits
//! (`nx[0]` of `logic [0:3] nx` forced the lowest bit), and a select outside
//! that reading was written instead of forced, so its release did nothing.
//! The values match Verilator 5.046; Verilator rejects a variable index in a
//! force target, so those cases expect the values of the constant ones.

use std::process::Command;

fn run(src: &str) -> Vec<String> {
    // Unique per call: these tests run as parallel threads of ONE process.
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_force_select_of_element_member_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tb.sv");
    std::fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "top",
            path.to_str().unwrap(),
            "--no-cache",
        ])
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .filter(|l| l.starts_with("T|"))
        .map(str::to_owned)
        .collect()
}

/// Each step forces a member or a select of it in its own copy of `v`
/// (`16'h1234`: `m[1]` is `8'h12`, its `nx` `4'h2`) and releases it.
fn expected(steps: &str) -> Vec<String> {
    let w: Vec<&str> = steps.split(' ').collect();
    w.chunks(2)
        .map(|p| format!("T|{} {}", p[0], p[1]))
        .collect()
}

/// `logic [0:3] nx`: `nx[0]` is the member's highest bit, and a part-select,
/// `+:` and `-:` count from the left (§7.4.1), on a variable.
#[test]
fn a_select_of_an_ascending_member_names_its_bits() {
    let got = run(
        r#"typedef struct packed { logic [3:0] we; logic [0:3] nx; } f_t;
typedef struct packed { f_t [1:0] m; } in_t;
module top;
  in_t v0, v1, v2, v3, v4;
  assign v0 = 16'h1234; assign v1 = 16'h1234; assign v2 = 16'h1234;
  assign v3 = 16'h1234; assign v4 = 16'h1234;
  int i = 1, k = 0;
  initial begin
    #1 force v0.m[1].nx = 4'h9; #1 $display("T|w %h", v0);
    #1 release v0.m[1].nx; #1 $display("T|wr %h", v0);
    #1 force v1.m[1].nx[0] = 1'b1; #1 $display("T|a %h", v1);
    #1 release v1.m[1].nx[0]; #1 $display("T|ar %h", v1);
    #1 force v2.m[1].nx[1:2] = 2'b01; #1 $display("T|b %h", v2);
    #1 release v2.m[1].nx[1:2]; #1 $display("T|br %h", v2);
    #1 force v3.m[1].nx[0+:2] = 2'b01; #1 $display("T|c %h", v3);
    #1 release v3.m[1].nx[0+:2]; #1 $display("T|cr %h", v3);
    #1 force v4.m[1].nx[3-:2] = 2'b01; #1 $display("T|d %h", v4);
    #1 release v4.m[1].nx[3-:2]; #1 $display("T|dr %h", v4);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        expected("w 1934 wr 1234 a 1a34 ar 1234 b 1234 br 1234 c 1634 cr 1234 d 1134 dr 1234")
    );
}

/// `logic [5:2] nx` on a net: `nx[2]` is the member's lowest bit. `nx[5-:2]`
/// was written to the net instead of forced, so its release left the bits.
#[test]
fn a_select_of_a_member_whose_range_does_not_end_at_zero() {
    let got = run(
        r#"typedef struct packed { logic [3:0] we; logic [5:2] nx; } f_t;
typedef struct packed { f_t [1:0] m; } in_t;
module top;
  wire in_t v0, v1, v2, v3, v4;
  assign v0 = 16'h1234; assign v1 = 16'h1234; assign v2 = 16'h1234;
  assign v3 = 16'h1234; assign v4 = 16'h1234;
  int i = 1, k = 2;
  initial begin
    #1 force v0.m[1].nx = 4'h9; #1 $display("T|w %h", v0);
    #1 release v0.m[1].nx; #1 $display("T|wr %h", v0);
    #1 force v1.m[1].nx[2] = 1'b1; #1 $display("T|a %h", v1);
    #1 release v1.m[1].nx[2]; #1 $display("T|ar %h", v1);
    #1 force v2.m[1].nx[4:3] = 2'b01; #1 $display("T|b %h", v2);
    #1 release v2.m[1].nx[4:3]; #1 $display("T|br %h", v2);
    #1 force v3.m[1].nx[2+:2] = 2'b01; #1 $display("T|c %h", v3);
    #1 release v3.m[1].nx[2+:2]; #1 $display("T|cr %h", v3);
    #1 force v4.m[1].nx[5-:2] = 2'b01; #1 $display("T|d %h", v4);
    #1 release v4.m[1].nx[5-:2]; #1 $display("T|dr %h", v4);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        expected("w 1934 wr 1234 a 1334 ar 1234 b 1234 br 1234 c 1134 cr 1234 d 1634 dr 1234")
    );
}

/// `logic [1:0][1:0] nx`: `nx[1]` is a two-bit element, `nx[1][0]` a bit of
/// it, `nx[0+:1]` one element. `nx[1][0]` was written instead of forced.
#[test]
fn a_select_of_a_two_dimension_member_takes_an_element() {
    let got = run(
        r#"typedef struct packed { logic [3:0] we; logic [1:0][1:0] nx; } f_t;
typedef struct packed { f_t [1:0] m; } in_t;
module top;
  in_t v0, v1, v2, v3, v4;
  assign v0 = 16'h1234; assign v1 = 16'h1234; assign v2 = 16'h1234;
  assign v3 = 16'h1234; assign v4 = 16'h1234;
  int i = 1, k = 1;
  initial begin
    #1 force v0.m[1].nx = 4'h9; #1 $display("T|w %h", v0);
    #1 release v0.m[1].nx; #1 $display("T|wr %h", v0);
    #1 force v1.m[1].nx[1] = 2'b01; #1 $display("T|a %h", v1);
    #1 release v1.m[1].nx[1]; #1 $display("T|ar %h", v1);
    #1 force v2.m[1].nx[0] = 2'b01; #1 $display("T|b %h", v2);
    #1 release v2.m[1].nx[0]; #1 $display("T|br %h", v2);
    #1 force v3.m[1].nx[1][0] = 1'b1; #1 $display("T|c %h", v3);
    #1 release v3.m[1].nx[1][0]; #1 $display("T|cr %h", v3);
    #1 force v4.m[1].nx[0+:1] = 2'b01; #1 $display("T|d %h", v4);
    #1 release v4.m[1].nx[0+:1]; #1 $display("T|dr %h", v4);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        expected("w 1934 wr 1234 a 1634 ar 1234 b 1134 br 1234 c 1634 cr 1234 d 1134 dr 1234")
    );
}

/// The same member one level deeper (`v.m[1].s.nx`), on a variable.
#[test]
fn a_select_of_a_member_one_level_deeper() {
    let got = run(r#"typedef struct packed { logic [5:2] nx; } g_t;
typedef struct packed { logic [3:0] we; g_t s; } f_t;
typedef struct packed { f_t [1:0] m; } in_t;
module top;
  in_t v0, v1, v2, v3, v4;
  assign v0 = 16'h1234; assign v1 = 16'h1234; assign v2 = 16'h1234;
  assign v3 = 16'h1234; assign v4 = 16'h1234;
  int i = 1, k = 2;
  initial begin
    #1 force v0.m[1].s.nx = 4'h9; #1 $display("T|w %h", v0);
    #1 release v0.m[1].s.nx; #1 $display("T|wr %h", v0);
    #1 force v1.m[1].s.nx[2] = 1'b1; #1 $display("T|a %h", v1);
    #1 release v1.m[1].s.nx[2]; #1 $display("T|ar %h", v1);
    #1 force v2.m[1].s.nx[4:3] = 2'b01; #1 $display("T|b %h", v2);
    #1 release v2.m[1].s.nx[4:3]; #1 $display("T|br %h", v2);
    #1 force v3.m[1].s.nx[2+:2] = 2'b01; #1 $display("T|c %h", v3);
    #1 release v3.m[1].s.nx[2+:2]; #1 $display("T|cr %h", v3);
    #1 force v4.m[1].s.nx[5-:2] = 2'b01; #1 $display("T|d %h", v4);
    #1 release v4.m[1].s.nx[5-:2]; #1 $display("T|dr %h", v4);
    $finish;
  end
endmodule
"#);
    assert_eq!(
        got,
        expected("w 1934 wr 1234 a 1334 ar 1234 b 1234 br 1234 c 1134 cr 1234 d 1634 dr 1234")
    );
}

/// Variable indices for the element and the bit (`v.m[i].nx[k]`, `[k+:2]`)
/// are taken when the statement runs and place the same bits.
#[test]
fn variable_indices_for_the_element_and_the_bit() {
    let got = run(
        r#"typedef struct packed { logic [3:0] we; logic [5:2] nx; } f_t;
typedef struct packed { f_t [1:0] m; } in_t;
module top;
  in_t v0, v1, v2, v3, v4;
  assign v0 = 16'h1234; assign v1 = 16'h1234; assign v2 = 16'h1234;
  assign v3 = 16'h1234; assign v4 = 16'h1234;
  int i = 1, k = 2;
  initial begin
    #1 force v0.m[i].nx = 4'h9; #1 $display("T|w %h", v0);
    #1 release v0.m[i].nx; #1 $display("T|wr %h", v0);
    #1 force v1.m[i].nx[k] = 1'b1; #1 $display("T|a %h", v1);
    #1 release v1.m[i].nx[k]; #1 $display("T|ar %h", v1);
    #1 force v2.m[i].nx[4:3] = 2'b01; #1 $display("T|b %h", v2);
    #1 release v2.m[i].nx[4:3]; #1 $display("T|br %h", v2);
    #1 force v3.m[i].nx[k+:2] = 2'b01; #1 $display("T|c %h", v3);
    #1 release v3.m[i].nx[k+:2]; #1 $display("T|cr %h", v3);
    #1 force v4.m[i].nx[5-:2] = 2'b01; #1 $display("T|d %h", v4);
    #1 release v4.m[i].nx[5-:2]; #1 $display("T|dr %h", v4);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        expected("w 1934 wr 1234 a 1334 ar 1234 b 1234 br 1234 c 1134 cr 1234 d 1634 dr 1234")
    );
}

/// Variable indices one level deeper, into a two-dimension member of a net.
#[test]
fn variable_indices_one_level_deeper_on_a_net() {
    let got = run(r#"typedef struct packed { logic [1:0][1:0] nx; } g_t;
typedef struct packed { logic [3:0] we; g_t s; } f_t;
typedef struct packed { f_t [1:0] m; } in_t;
module top;
  wire in_t v0, v1, v2, v3, v4;
  assign v0 = 16'h1234; assign v1 = 16'h1234; assign v2 = 16'h1234;
  assign v3 = 16'h1234; assign v4 = 16'h1234;
  int i = 1, k = 1;
  initial begin
    #1 force v0.m[i].s.nx = 4'h9; #1 $display("T|w %h", v0);
    #1 release v0.m[i].s.nx; #1 $display("T|wr %h", v0);
    #1 force v1.m[i].s.nx[k] = 2'b01; #1 $display("T|a %h", v1);
    #1 release v1.m[i].s.nx[k]; #1 $display("T|ar %h", v1);
    #1 force v2.m[i].s.nx[0] = 2'b01; #1 $display("T|b %h", v2);
    #1 release v2.m[i].s.nx[0]; #1 $display("T|br %h", v2);
    #1 force v3.m[i].s.nx[k][0] = 1'b1; #1 $display("T|c %h", v3);
    #1 release v3.m[i].s.nx[k][0]; #1 $display("T|cr %h", v3);
    #1 force v4.m[i].s.nx[0+:1] = 2'b01; #1 $display("T|d %h", v4);
    #1 release v4.m[i].s.nx[0+:1]; #1 $display("T|dr %h", v4);
    $finish;
  end
endmodule
"#);
    assert_eq!(
        got,
        expected("w 1934 wr 1234 a 1634 ar 1234 b 1134 br 1234 c 1634 cr 1234 d 1134 dr 1234")
    );
}

/// A member numbered down to 0 (`logic [3:0] nx`), whose labels are its bits.
#[test]
fn a_member_numbered_down_to_zero_is_unchanged() {
    let got = run(r#"typedef struct packed { logic [3:0] nx; } g_t;
typedef struct packed { logic [3:0] we; g_t s; } f_t;
typedef struct packed { f_t [1:0] m; } in_t;
module top;
  wire in_t v0, v1, v2, v3, v4;
  assign v0 = 16'h1234; assign v1 = 16'h1234; assign v2 = 16'h1234;
  assign v3 = 16'h1234; assign v4 = 16'h1234;
  int i = 1, k = 0;
  initial begin
    #1 force v0.m[1].s.nx = 4'h9; #1 $display("T|w %h", v0);
    #1 release v0.m[1].s.nx; #1 $display("T|wr %h", v0);
    #1 force v1.m[1].s.nx[0] = 1'b1; #1 $display("T|a %h", v1);
    #1 release v1.m[1].s.nx[0]; #1 $display("T|ar %h", v1);
    #1 force v2.m[1].s.nx[2:1] = 2'b01; #1 $display("T|b %h", v2);
    #1 release v2.m[1].s.nx[2:1]; #1 $display("T|br %h", v2);
    #1 force v3.m[1].s.nx[0+:2] = 2'b01; #1 $display("T|c %h", v3);
    #1 release v3.m[1].s.nx[0+:2]; #1 $display("T|cr %h", v3);
    #1 force v4.m[1].s.nx[3-:2] = 2'b01; #1 $display("T|d %h", v4);
    #1 release v4.m[1].s.nx[3-:2]; #1 $display("T|dr %h", v4);
    $finish;
  end
endmodule
"#);
    assert_eq!(
        got,
        expected("w 1934 wr 1234 a 1334 ar 1234 b 1234 br 1234 c 1134 cr 1234 d 1634 dr 1234")
    );
}
