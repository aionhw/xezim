//! Regression cases for deferred writes, scoped calls and timing.
use std::process::Command;

fn run(src: &str, args: &[&str], ok: bool) -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "sv_reg_{}_{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.sv"), src).unwrap();
    if src.contains("d.sdf") || !args.is_empty() {
        std::fs::write(
            dir.join("d.sdf"),
            r#"(DELAYFILE (DESIGN "t") (DIVIDER /) (TIMESCALE 1ps)
 (CELL (CELLTYPE "t") (INSTANCE) (DELAY (ABSOLUTE (NETDELAY n (10) (30))))))"#,
        )
        .unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "--error-exit"])
        .args(args)
        .arg("t.sv")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.success(), ok, "{log}");
    log
}

/// IEEE 1800-2023 §30.4.4.1.
#[test]
fn path_condition_has_own_width() {
    let src = r#"
`timescale 1ns/1ns
module cell3(input a, b, output y);
  buf (y, a);
  specify
    if (~b) (a => y) = 3;
    ifnone (a => y) = 7;
  endspecify
endmodule
module tb;
  reg a = 0, b = 1; wire y;
  cell3 u(a, b, y);
  initial begin
    #10 a = 1;
    @(y) $display("delay %0d", $time - 10);
    $finish;
  end
endmodule
"#;
    for cond in ["~b", "b ~^ 1'b0", "~(b & b)"] {
        let log = run(&src.replace("~b", cond), &[], true);
        assert!(log.contains("delay 7"), "{log}");
    }
}

/// IEEE 1800-2023 §32.4, §32.9.
#[test]
fn runtime_netdelay_vector() {
    let src = r#"
`timescale 1ps/1ps
module t;
  reg [3:0] w = 0;
  wire [3:0] n;
  assign n = w & 4'hf;
  initial begin
    $sdf_annotate("d.sdf", t);
    #100 w = 15;
    #100 w = 0;
    #100 $finish;
  end
  always @(n) if ($time > 99) $display("%b after %0d", n, $time % 100);
endmodule
"#;
    let log = run(src, &[], true);
    assert!(
        log.contains("1111 after 10") && log.contains("0000 after 30"),
        "{log}"
    );
}

/// IEEE 1800-2023 §32.4.
#[test]
fn independent_bit_delays() {
    let src = r#"
`timescale 1ps/1ps
module t;
  reg [1:0] v = 0;
  wire [1:0] n;
  assign n[0] = v[0];
  assign n[1] = v[1];
  initial begin
    #100 v = 3;
    #100 v = 0;
    #100 $finish;
  end
  always @(n) if ($time > 99) $display("%b at %0d", n, $time);
endmodule
"#;
    for runtime in [false, true] {
        let src = if runtime {
            src.replace(
                "initial begin",
                r#"initial begin $sdf_annotate("d.sdf", t);"#,
            )
        } else {
            src.to_string()
        };
        let log = run(&src, if runtime { &[] } else { &["--sdf", "d.sdf"] }, true);
        let times: Vec<_> = log
            .lines()
            .filter(|l| l.contains(" at ") && l.starts_with(['0', '1']))
            .collect();
        assert_eq!(times, ["11 at 110", "00 at 230"], "{log}");
    }
}

/// IEEE 1800-2023 §21.2, §9.2.2.4.
#[test]
fn fallback_output_exactly_once() {
    let src = r#"
module top;
  logic clk = 0;
  logic [7:0] data, last;
  int count;
  always @(posedge clk) begin
    $display("t=%0t data=%h", $time, data);
    count++;
    last <= data;
  end
  initial begin
    repeat (2) begin #5 clk = 1; #5 clk = 0; end
    data = 8'h5a;
    repeat (2) begin #5 clk = 1; #5 clk = 0; end
    $display("count=%0d last=%h", count, last);
  end
endmodule
"#;
    let log = run(src, &[], true);
    for t in [5, 15, 25, 35] {
        assert_eq!(log.matches(&format!("t={t} data=")).count(), 1, "{log}");
    }
    assert!(log.contains("count=4 last=5a"), "{log}");
}

/// IEEE 1800-2023 §8.25, §10.4.2.
#[test]
fn deferred_static_array_specialization() {
    let src = r#"
module top;
  class store #(int N = 1);
    static int data [2];
    static function void put(int i, int v); data[i] <= v; endfunction
    static function void now(int i, int v); data[i] = v; endfunction
    function void inst(int i, int v); data[i] <= v; endfunction
  endclass
  class plain;
    static int data [2];
    static function void put(int i, int v); data[i] <= v; endfunction
  endclass
  store #(4) h = new;
  initial begin
    store #(4)::put(0, 6); store #()::put(0, 7); plain::put(0, 8);
    #1 $display("static method: %0d, default: %0d, plain class: %0d", store #(4)::data[0], store #()::data[0], plain::data[0]);
    store #(4)::now(1, 5); h.inst(0, 9);
    #1 $display("blocking: %0d, instance method: %0d", store #(4)::data[1], store #(4)::data[0]);
  end
endmodule
"#;
    for default in ["store #()::put(0, 7);", ""] {
        let log = run(&src.replace("store #()::put(0, 7);", default), &[], true);
        let expected = if default.is_empty() { 0 } else { 7 };
        assert!(
            log.contains(&format!(
                "static method: 6, default: {expected}, plain class: 8"
            )),
            "{log}"
        );
        assert!(log.contains("blocking: 5, instance method: 9"), "{log}");
    }
}

/// IEEE 1800-2023 §8.23, §8.25.
#[test]
fn static_alias_before_builtin() {
    let src = r#"
class C #(int W = 4);
  static function int size();     return W; endfunction
  static function int num();      return W; endfunction
  static function int min(int a); return W + a; endfunction
  static function int foo();      return W; endfunction
endclass
typedef C #(7) c7;
class user #(type T = c7);
  static function int s(); return T::size(); endfunction
  static function int m(); return T::min(100); endfunction
  static function int f(); return T::foo(); endfunction
endclass
module top;
  c7 h;
  initial begin
    $display("typedef: %0d %0d %0d %0d", c7::size(), c7::num(), c7::min(100), c7::foo());
    $display("parameter: %0d %0d %0d", user#()::s(), user#()::m(), user#()::f());
    $display("class: %0d %0d %0d", C#(7)::size(), C#(7)::min(100), C#(7)::foo());
    $display("null: %0d %0d %0d", h.size(), h.min(100), h.foo());
    h = new;
    $display("object: %0d %0d %0d", h.size(), h.min(100), h.foo());
  end
endmodule
"#;
    let log = run(src, &[], true);
    assert!(
        log.contains("typedef: 7 7 107 7") && log.contains("parameter: 7 107 7"),
        "{log}"
    );
}

/// IEEE 1800-2023 §8.10, §8.23.
#[test]
fn class_locator_names() {
    let src = r#"
package pk;
  class c #(int N = 1);
    static c #(N) one = new;
    function int max(int x); return N + x; endfunction
    function int top(int x); return N + x; endfunction
  endclass
endpackage
module top;
  int s, t, u, v;
  pk::c #(9) h;
  initial begin
    s = pk::c #(9)::one.max(1);
    t = pk::c #(9)::one.top(1);
    h = pk::c #(9)::one;
    u = h.max(1);
    v = 0 + pk::c #(9)::one.max(1);
    $display("assigned: %0d %0d %0d, in an expression: %0d", s, t, u, v);
  end
endmodule
"#;
    for method in ["min", "max"] {
        let log = run(&src.replace("max", method), &[], true);
        assert!(
            log.contains("assigned: 10 10 10, in an expression: 10"),
            "{log}"
        );
    }
}

/// IEEE 1800-2023 §6.19.
#[test]
fn enum_context() {
    let src = r#"
module top;
  localparam int R = 6;
  typedef enum longint {A = -4, B} l_t;
  typedef enum logic signed [7:0] {C = 3'(R), D} s_t;
  typedef enum logic [2:0] {E = '1, H = 1} f_t;
  typedef enum logic [7:0] {I = 3'(R), J} u_t;
  initial $display("unsigned %0d %0d", I, J);
  typedef enum logic [3:0] {F = 3'd7 + 3'd2, G} w_t;
  initial $display("sign %0d %0d %0d %0d fill %0d width %0d %0d", A, B, C, D, E, F, G);
endmodule
"#;
    let log = run(src, &[], true);
    assert!(log.contains("unsigned 254 255"), "{log}");
    assert!(log.contains("sign -4 -3 -2 -1 fill 7 width 9 10"), "{log}");
}

/// IEEE 1800-2023 §6.19.
#[test]
fn enum_overflow_in_class_and_package() {
    for (scope, end) in [("class c", "endclass"), ("package p", "endpackage")] {
        for expr in ["8", "{2'b11,2'b00}"] {
            let src = format!(
                "{scope}; typedef enum logic [2:0] {{A={expr}, B}} e_t; {end} module top; endmodule"
            );
            let log = run(&src, &[], false);
            assert!(
                log.contains("enum member 'A'") && log.contains("too large"),
                "{log}"
            );
        }
    }
}
