//! IEEE 1800-2023 §10.10, §10.10.1 — a typed unpacked-array assignment
//! pattern item of an unpacked array concatenation contributes all of its
//! elements in left-to-right order, whatever its declared bounds are.
//! `AI3'{5, 6, 7}` with `AI3[1:3]` used to contribute only `{5, 6}`: the
//! pattern storage was read back at indices `0..3` instead of `1..=3`.

use xezim::simulate;

#[test]
fn unpacked_concat_typed_pattern_bounds() {
    let src = r#"
module top;
  typedef int AI3[1:3];
  typedef int AI0[0:2];
  typedef int AI2[2][2];
  AI3 A3;
  int A9[1:9];
  int b[6];
  int q[$];
  int c[4];
  initial begin
    A3 = '{1, 2, 3};
    A9 = {A3, 4, AI3'{5, 6, 7}, 8, 9};
    $display("A9=%p", A9);
    b = {AI0'{10, 11, 12}, AI3'{20, 21, 22}};
    $display("B=%p", b);
    q = {AI3'{7, 8, 9}, 10};
    $display("Q=%p", q);
    c = {AI2'{'{1, 2}, '{3, 4}}};
    $display("C=%p", c);
    $finish;
  end
endmodule
"#;
    let out: Vec<String> = simulate(src, 100)
        .expect("sim")
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect();
    for want in [
        "A9='{1, 2, 3, 4, 5, 6, 7, 8, 9}",
        "B='{10, 11, 12, 20, 21, 22}",
        "Q='{7, 8, 9, 10}",
        "C='{1, 2, 3, 4}",
    ] {
        assert!(out.iter().any(|m| m == want), "missing {want:?}; got {out:?}");
    }
}
