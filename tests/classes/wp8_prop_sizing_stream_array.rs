//! Wave 3 WP-8 — class property expression sizing, signedness, part-selects,
//! struct-array fields & streaming (#3175, #3176, #3188, #3185, #3177, #3181).
//!
//! 1. #3175: compiled always-blocks/free functions resolve class-property and
//!    struct-member operand widths (`o.addr < base + len` compares at 64 bits).
//! 2. #3176: an unsigned class-property operand makes conditional/arithmetic
//!    expressions unsigned per §11.8.1/§11.8.2 (`pick ? o.u : (i >>> 1)`).
//! 3. #3188: a signed RHS stored into a part-select of a class property is
//!    sign-extended to the member width (`o.m[59:56] = neg`).
//! 4. #3185: task-body part-select store into an array element inside a class
//!    property's struct (`b.s.a[3][15:8] = 8'hab`).
//! 5. #3177: packed-struct field reads/writes inside a class's queue or
//!    dynamic array of structs (`b.q[0].hdr.len`, `b.d[0].hdr.len`).
//! 6. #3181: true packed bit width of a fixed-size array class property used
//!    as a streaming-concatenation target (`b.b = {>>{v}}`, 4 x 8 = 32 bits).
//! All expected values were verified byte-for-byte against reference simulators.

use xezim::simulate;

fn run(src: &str) -> Vec<String> {
    simulate(src, 100_000)
        .unwrap_or_else(|e| panic!("simulate failed: {e}"))
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

fn has(messages: &[String], needle: &str) -> bool {
    messages.iter().any(|m| m.contains(needle))
}

#[test]
fn class_prop_width_signed_partselect_quant_3175_3176_3188() {
    // #3175 (always-block width), #3176 (unsigned propagation), #3188 (signed
    // part-select store) in one MWE:
    //   o.addr is 64-bit 0xffff_f800; base+len = 0xffff_f000+0x1000 = 0x1_0000_0000,
    //   so in 64 bits addr < base+len is TRUE (lt=1). The unsigned o.u operand
    //   makes `(i >>> 1)` unsigned (0x7ffffffc, not sign-extended). And storing
    //   signed -2 into m[59:56] sign-extends to 1110 -> m = 0e00000000000000.
    let out = run(
        r#"
module top;
  class item; bit [63:0] addr; bit [63:0] m; bit [31:0] u; endclass
  item o = new;
  bit signed [1:0] neg = -2;
  bit [31:0] base = 32'hffff_f000, len = 32'h1000;
  int i = -8;
  bit pick = 0, clk = 0, lt;
  logic [63:0] r;
  always @(posedge clk) lt = o.addr < base + len;
  initial begin
    o.addr = 64'hffff_f800;
    o.m[59:56] = neg;
    r = pick ? o.u : (i >>> 1);
    #1 clk = 1;
    #1 $display("T|m=%h r=%h lt=%b", o.m, r, lt);
  end
endmodule
"#,
    );
    assert!(
        has(&out, "T|m=0e00000000000000 r=000000007ffffffc lt=1"),
        "classe prop width/signedness/part-select broken: {out:?} (expect T|m=0e00000000000000 r=000000007ffffffc lt=1)"
    );
}

#[test]
fn struct_array_field_streaming_queue_dynarray_3185_3177_3181() {
    // #3185 (task part-select into struct array element), #3177 (packed-struct
    // field in queue/dynamic array of structs), #3181 (streaming-concat into a
    // fixed-size array class property) in one MWE:
    //   store() puts 0xab into s.a[3][15:8] -> a[3]=0000ab00.
    //   q[0].hdr.len and d[0].hdr.len after pushing hdr=0xabcdef give cdef.
    //   b = {>>{v}} unpacks v=32'h00112233 into the 4x8 array b=00112233
    //   (b[0]=00, b[1]=11, b[2]=22, b[3]=33).
    let out = run(
        r#"
module top;
  typedef struct packed { bit [7:0] kind; bit [15:0] len; } hdr_t;
  typedef struct { hdr_t hdr; } item_t;
  typedef struct { bit [31:0] a[4]; } arr_s_t;
  class box;
    arr_s_t s;
    item_t q[$], d[];
    byte unsigned b[4];
  endclass
  box bx = new;
  item_t t;
  bit [31:0] v = 32'h00112233;
  task store(); bx.s.a[3][15:8] = 8'hab; endtask
  initial begin
    t.hdr = 24'habcdef;
    bx.q.push_back(t);
    bx.d = new[1]; bx.d[0] = t;
    store();
    bx.b = {>>{v}};
    $display("T|a3=%h qlen=%h dlen=%h b=%h%h%h%h",
             bx.s.a[3], bx.q[0].hdr.len, bx.d[0].hdr.len,
             bx.b[0], bx.b[1], bx.b[2], bx.b[3]);
  end
endmodule
"#,
    );
    assert!(
        has(&out, "T|a3=0000ab00 qlen=cdef dlen=cdef b=00112233"),
        "class struct-array field / streaming broken: {out:?} (expect T|a3=0000ab00 qlen=cdef dlen=cdef b=00112233)"
    );
}
#[test]
fn stream_into_fixed_return_array() {
    let out = run(r#"
module top;
  typedef byte unsigned bytes_t [4];
  function automatic bytes_t reverse(bit [31:0] v);
    return {<<8{v}};
  endfunction
  bytes_t r;
  initial begin
    r = reverse(32'h00112233);
    $display("T|%h%h%h%h", r[0], r[1], r[2], r[3]);
  end
endmodule
"#);
    assert!(has(&out, "T|33221100"), "{out:?}");
}

#[test]
fn unpacked_members_contribute_width_and_signedness() {
    let out = run(r#"
module top;
  struct { bit [7:0] n; bit [31:0] u; int signed i; } s;
  bit pick;
  int i = -8;
  bit [15:0] shifted;
  logic [63:0] a, b;
  task show();
    shifted = (~s.n) >> 4;
    a = pick ? s.u : (i >>> 1);
    b = pick ? s.i : (i >>> 1);
    $display("T|%h %h %h", shifted, a, b);
  endtask
  initial begin s.n = 8'h5a; show(); end
endmodule
"#);
    assert!(has(&out, "T|0ffa 000000007ffffffc fffffffffffffffc"), "{out:?}");
}
