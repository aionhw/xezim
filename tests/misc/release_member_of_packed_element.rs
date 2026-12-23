//! §10.6.2: a `release` of part of a variable gives those bits back to the
//! variable's continuous assignment at once. A member of an element of a
//! packed array member (`v.m[1].nx`, with `v.m` an array of packed structs)
//! lies in the variable `v`; the force and its release looked for `v`
//! among the prefixes of the member chain and stopped at the element
//! `v.m[1]`, so the release left the forced bits in place until the
//! driver changed. The values match Verilator 5.046.

use std::process::Command;

fn run(src: &str) -> Vec<String> {
    // Unique per call: these tests run as parallel threads of ONE process.
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_release_member_of_element_{}_{}",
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

/// `release v.m[1].nx` gives the member's bits back to the continuous
/// assignment of `v` at once.
#[test]
fn release_of_a_member_of_an_element_restores_the_driver() {
    let got = run(
        r#"typedef struct packed { logic [3:0] we; logic [3:0] nx; } f_t;
typedef struct packed { f_t [1:0] m; } in_t;
module top; in_t v; assign v = 16'h1234;
  initial begin #1 force v.m[1].nx = 4'hf; #1 $display("T|1 %h", v); release v.m[1].nx; #1 $display("T|2 %h", v); end
endmodule
"#,
    );
    assert_eq!(got, ["T|1 1f34", "T|2 1234"]);
}

/// After the release the member follows the driver again when the driver
/// changes.
#[test]
fn the_released_member_follows_its_driver() {
    let got = run(
        r#"typedef struct packed { logic [3:0] we; logic [3:0] nx; } f_t;
typedef struct packed { f_t [1:0] m; } in_t;
module top; in_t v; logic [15:0] c = 16'h1234; assign v = c;
  initial begin #1 force v.m[1].nx = 4'hf; #1 $display("T|1 %h", v); release v.m[1].nx; #1 $display("T|2 %h", v); c = 16'h5678; #1 $display("T|3 %h", v); end
endmodule
"#,
    );
    assert_eq!(got, ["T|1 1f34", "T|2 1234", "T|3 5678"]);
}

/// The same for element 0, whose bits start at bit 0 of the variable.
#[test]
fn release_of_a_member_of_element_zero() {
    let got = run(
        r#"typedef struct packed { logic [3:0] we; logic [3:0] nx; } f_t;
typedef struct packed { f_t [1:0] m; } in_t;
module top; in_t v; assign v = 16'h1234;
  initial begin #1 force v.m[0].nx = 4'hf; #1 $display("T|1 %h", v); release v.m[0].nx; #1 $display("T|2 %h", v); end
endmodule
"#,
    );
    assert_eq!(got, ["T|1 123f", "T|2 1234"]);
}

/// `release v.m[1]` releases the member forced inside the element.
#[test]
fn release_of_the_element_releases_its_member() {
    let got = run(
        r#"typedef struct packed { logic [3:0] we; logic [3:0] nx; } f_t;
typedef struct packed { f_t [1:0] m; } in_t;
module top; in_t v; assign v = 16'h1234;
  initial begin #1 force v.m[1].nx = 4'hf; #1 $display("T|1 %h", v); release v.m[1]; #1 $display("T|2 %h", v); end
endmodule
"#,
    );
    assert_eq!(got, ["T|1 1f34", "T|2 1234"]);
}

/// Two members of two elements forced at once and released one at a time:
/// each release gives back only its own bits.
#[test]
fn two_members_released_one_at_a_time() {
    let got = run(
        r#"typedef struct packed { logic [3:0] we; logic [3:0] nx; } f_t;
typedef struct packed { f_t [1:0] m; } in_t;
module top; in_t v; assign v = 16'h1234;
  initial begin #1 force v.m[1].nx = 4'hf; force v.m[0].we = 4'he; #1 $display("T|1 %h", v); release v.m[1].nx; #1 $display("T|2 %h", v); release v.m[0].we; #1 $display("T|3 %h", v); end
endmodule
"#,
    );
    assert_eq!(got, ["T|1 1fe4", "T|2 12e4", "T|3 1234"]);
}

/// The member of an element beside the forms that already worked: an element
/// (`w.m[1]`), a member of a member (`y.a.nx`), a select of an element
/// (`z[1][3:0]`) and a member of an element of an array variable (`u[1].nx`).
#[test]
fn each_form_of_member_release_restores_the_driver() {
    let got = run(
        r#"typedef struct packed { logic [3:0] we; logic [3:0] nx; } f_t;
typedef struct packed { f_t [1:0] m; } in_t;
typedef struct packed { f_t a; f_t b; } nn_t;
module top; in_t v, w; nn_t y; logic [1:0][7:0] z; f_t [1:0] u;
  assign v = 16'h1234; assign w = 16'h1234; assign y = 16'h1234; assign z = 16'h1234; assign u = 16'h1234;
  initial begin #1 force v.m[1].nx = 4'hf; force w.m[1] = 8'hff; force y.a.nx = 4'hf; force z[1][3:0] = 4'hf; force u[1].nx = 4'hf;
    #1 $display("T|1 %h %h %h %h %h", v, w, y, z, u);
    release v.m[1].nx; release w.m[1]; release y.a.nx; release z[1][3:0]; release u[1].nx; #1 $display("T|2 %h %h %h %h %h", v, w, y, z, u); end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "T|1 1f34 ff34 1f34 1f34 1f34",
            "T|2 1234 1234 1234 1234 1234"
        ]
    );
}

/// §23.6: a member named through the top module (`top.v.nx`), also from an
/// instance that has a signal of the same name. The released bits follow the
/// driver again, before and after it changes.
#[test]
fn a_member_named_through_the_top_module() {
    let got = run(
        r#"typedef struct packed { logic [3:0] we; logic [3:0] nx; } f_t;
module sub; logic [7:0] v = 8'hee; initial begin #5 force top.v.we = 4'ha; #2 release top.v.we; end endmodule
module top; f_t v; logic [7:0] c = 8'h12; assign v = c; sub u();
  initial begin
    #1 force top.v.nx = 4'h7; c = 8'h34; #1 $display("T|1 %h", v);
    release top.v.nx; #1 $display("T|2 %h", v); c = 8'h56; #1 $display("T|3 %h", v);
    #2 $display("T|4 %h %h", v, u.v); #2 $display("T|5 %h %h", v, u.v);
  end
endmodule
"#,
    );
    assert_eq!(got, ["T|1 37", "T|2 34", "T|3 56", "T|4 a6 ee", "T|5 56 ee"]);
}
