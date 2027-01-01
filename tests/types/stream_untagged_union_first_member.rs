//! IEEE 1800-2023 §11.4.14.1: an untagged union streams as its
//! first-declared member only, and §11.4.14 widens that stream to a wider
//! fixed-size target by filling with zero bits on the right. A design
//! whose only aggregate was such a union streamed it at its largest
//! member's width instead (the stream-operand type walk was gated on an
//! unpacked struct existing somewhere in the design).

use xezim::simulate;

#[test]
fn untagged_union_streams_first_member_only() {
    let out: Vec<String> = simulate(
        r#"module top;
  typedef union { byte u8; int u32; } u8_t;
  typedef union { int u32; byte u8; } u32_t;
  u8_t un, un2;
  u32_t wide;
  u8_t arr[2];
  bit [15:0] y;
  bit [39:0] y32;
  byte q[$];
  initial begin
    un.u8 = 8'h5A;
    y = {>>{un}};
    $display("R %h %0d", y, y === 16'h5a00);
    q = {>>{un}};
    $display("R %0d %h", q.size(), q[0]);
    wide.u32 = 32'h11223344;
    y32 = {>>{wide}};
    $display("R %h", y32);
    arr[0].u8 = 8'h5A;
    arr[1].u8 = 8'hA5;
    y = {>>{arr}};
    $display("R %h", y);
    {>>{un2}} = 8'h3C;
    $display("R %h", un2.u8);
  end
endmodule
"#,
        10_000,
    )
    .expect("simulate")
    .output
    .iter()
    .map(|l| l.message.clone())
    .filter(|m| m.starts_with("R "))
    .collect();
    assert_eq!(
        out,
        ["R 5a00 1", "R 1 5a", "R 1122334400", "R 5aa5", "R 3c"]
    );
}
