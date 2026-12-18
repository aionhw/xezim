//! IEEE 1800-2023 §17.7: a checker variable declared `rand` is a free
//! variable; §17.7.2 starts one not initialized in its declaration with an
//! unconstrained random value. A constant free variable keeps that draw.
//! `rand bit r;` in a checker
//! was a parse error.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect()
}

#[test]
fn a_free_checker_variable_starts_random_and_keeps_its_value() {
    let out = lines(
        r#"
checker ck(event clk, int id);
  rand const bit [255:0] r;
  rand const bit [7:0] k = 8'h5a;
  always_ff @clk $display("R %0d hi=%0h lo=%0h k=%0h", id, r[255:128], r[127:0], k);
endchecker
module t;
  bit clk = 0;
  always #5 clk = ~clk;
  ck c1(posedge clk, 1);
  ck c2(posedge clk, 2);
  initial #20 $finish;
endmodule
"#,
    );
    assert_eq!(out.len(), 4, "{out:?}");
    let value = |id: &str| -> Vec<&str> {
        out.iter()
            .filter(|l| l.starts_with(&format!("R {id} ")))
            .map(|l| l.as_str())
            .collect()
    };
    let (a, b) = (value("1"), value("2"));
    // Each instance keeps one value; the two draw independently.
    assert_eq!(a[0], a[1]);
    assert_eq!(b[0], b[1]);
    assert_ne!(a[0].split(' ').nth(2), b[0].split(' ').nth(2), "{out:?}");
    assert!(a[0].ends_with("k=5a") && b[0].ends_with("k=5a"), "{out:?}");
    // The high half of the 256-bit value needs its own random words.
    let high = |line: &str| {
        let value = line.split_whitespace().nth(2).unwrap().trim_start_matches("hi=");
        u128::from_str_radix(value, 16).unwrap()
    };
    assert!(high(a[0]) != 0 || high(b[0]) != 0, "{out:?}");
}

/// IEEE 1800-2023 §17.7.2: checker free variables use the full width
/// of a declared alias or packed aggregate.
#[test]
fn aliases_and_packed_struct_free_variables_receive_a_draw() {
    let out = lines(r#"
typedef bit [63:0] word_t;
typedef struct packed { bit [31:0] a; bit [31:0] b; } pair_t;
checker ck(event clk);
  rand const word_t rt;
  rand const bit [63:0] rd;
  rand word_t ft;
  rand bit [63:0] fd;
  rand const pair_t pt;
  always_ff @clk $display("R rt=%0h rd=%0h ft=%0h fd=%0h pt=%0h", rt, rd, ft, fd, pt);
endchecker
module t;
  bit clk = 0;
  always #5 clk = ~clk;
  ck c1(posedge clk);
  initial #12 $finish;
endmodule
"#);
    assert_eq!(out.len(), 1, "{out:?}");
    for field in out[0].split_whitespace().skip(1) {
        let (_, hex) = field.split_once('=').expect("name and value");
        assert_ne!(u64::from_str_radix(hex, 16).expect("64 bits"), 0, "{out:?}");
    }
}
