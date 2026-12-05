//! Sibling class struct, signedness, and NBA fixes (§6.11.1, §7.2, §7.4.5, §10.4.2, §10.9.2):
//! - #1803: packed struct element member signedness in class collections & call returns
//! - #1806: NBA to array member of struct element (static, queue, module array)
//! - #1807: struct formal assigned to struct class property preserves unpacked-array members
//! - #1808: NBA of assignment pattern to class struct property or array element
//! - #1809: NBA of struct to class struct property (`d <= q[0]`) and module struct from class queue (`ms <= h.q[1]`)
//! - #1810: whole-struct NBA between array elements in a clocked `for` loop (`stage[i] <= stage[i-1]`)
//! - #1811: static struct array member cells seeded at startup with declared width/signedness
//! - #1812: store signedness into member of unpacked struct class property (`h.d.sb[1] = 9'h1FF`)

#[test]
fn class_struct_signedness_formal_copy_and_nba_siblings_1803_to_1812() {
    let sv = r#"
typedef struct packed {
  byte hi;
  bit [7:0] lo;
} pitem_t;

typedef struct {
  int m0;
  int tail[2];
  byte sb[2];
} item_t;

class Box;
  pitem_t pq[$];
  item_t d;
  item_t arr[2];
  item_t q[$];
  static item_t sarr[2];

  function void take(item_t s);
    d = s;
  endfunction

  function pitem_t mk_p();
    pitem_t p;
    p.hi = -8'sd128;
    p.lo = 8'h5A;
    return p;
  endfunction
endclass

module top;
  logic clk = 0;
  always #5 clk = ~clk;

  Box h;
  item_t ms;
  item_t av[2];
  item_t stage[4];
  int fails;

  always @(posedge clk) begin
    for (int i = 3; i > 0; i--) begin
      stage[i] <= stage[i - 1];
    end
  end

  initial begin
    item_t src;
    pitem_t p;
    int v_hi, v_call_hi;
    fails = 0;
    h = new;

    // #1803: packed struct member signedness in class queue & call return
    p.hi = 8'h80;
    p.lo = 8'h12;
    h.pq.push_back(p);
    v_hi = h.pq[0].hi;
    v_call_hi = h.mk_p().hi;
    if (v_hi != -128) begin $display("FAIL 1803_pq %0d", v_hi); fails++; end
    if (v_call_hi != -128) begin $display("FAIL 1803_call %0d", v_call_hi); fails++; end

    // #1812: signedness on store into member of unpacked struct class property
    h.d.sb[1] = 9'h1FF;
    if (int'(h.d.sb[1]) != -1) begin $display("FAIL 1812 %0d", int'(h.d.sb[1])); fails++; end

    // #1807: struct formal assigned to class struct property preserves array members
    src.m0 = 10; src.tail[0] = 20; src.tail[1] = 30; src.sb[0] = 1; src.sb[1] = 2;
    h.take(src);
    if (h.d.m0 != 10 || h.d.tail[0] != 20 || h.d.tail[1] != 30) begin
      $display("FAIL 1807 %0d %0d %0d", h.d.m0, h.d.tail[0], h.d.tail[1]); fails++;
    end

    // #1808: NBA of assignment pattern to class struct property & array element
    h.d <= '{47, '{48, 49}, '{-1, -2}};
    h.arr[1] <= '{m0: 11, tail: '{12, 13}, sb: '{3, 4}};
    #1;
    if (h.d.m0 != 47 || h.d.tail[0] != 48 || h.d.tail[1] != 49) begin
      $display("FAIL 1808_prop %0d %0d %0d", h.d.m0, h.d.tail[0], h.d.tail[1]); fails++;
    end
    if (h.arr[1].m0 != 11 || h.arr[1].tail[0] != 12 || h.arr[1].tail[1] != 13) begin
      $display("FAIL 1808_arr %0d %0d %0d", h.arr[1].m0, h.arr[1].tail[0], h.arr[1].tail[1]); fails++;
    end

    // #1809: NBA of struct to class struct property & module struct from class queue
    src.m0 = 70; src.tail[0] = 71; src.tail[1] = 72;
    h.q.push_back(src);
    src.m0 = 80; src.tail[0] = 81; src.tail[1] = 82;
    h.q.push_back(src);
    h.d <= h.q[0];
    ms <= h.q[1];
    #1;
    if (h.d.m0 != 70 || h.d.tail[0] != 71 || h.d.tail[1] != 72) begin
      $display("FAIL 1809_prop %0d %0d %0d", h.d.m0, h.d.tail[0], h.d.tail[1]); fails++;
    end
    if (ms.m0 != 80 || ms.tail[0] != 81 || ms.tail[1] != 82) begin
      $display("FAIL 1809_mod %0d %0d %0d", ms.m0, ms.tail[0], ms.tail[1]); fails++;
    end

    // #1806 & #1811: static struct array member cells + NBA to array member of struct element
    Box::sarr[1].sb[1] = 9'h1FF;
    if (int'(Box::sarr[1].sb[1]) != -1) begin
      $display("FAIL 1811_sign %0d", int'(Box::sarr[1].sb[1])); fails++;
    end
    Box::sarr[1].tail[1] <= 9;
    h.q[0].tail[1] <= 19;
    av[1].tail[0] <= 29;
    #1;
    if (Box::sarr[1].tail[1] != 9) begin $display("FAIL 1806_static %0d", Box::sarr[1].tail[1]); fails++; end
    if (h.q[0].tail[1] != 19) begin $display("FAIL 1806_queue %0d", h.q[0].tail[1]); fails++; end
    if (av[1].tail[0] != 29) begin $display("FAIL 1806_mod %0d", av[1].tail[0]); fails++; end

    // #1810: whole-struct copy between array elements in clocked for-loop
    stage[0].m0 = 123; stage[0].tail[0] = 456; stage[0].tail[1] = 789;
    repeat (3) @(posedge clk);
    #1;
    if (stage[3].m0 != 123 || stage[3].tail[0] != 456 || stage[3].tail[1] != 789) begin
      $display("FAIL 1810 %0d %0d %0d", stage[3].m0, stage[3].tail[0], stage[3].tail[1]); fails++;
    end

    $display("FAILS=%0d", fails);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(sv, 1000).unwrap();
    let out: String = sim.output.iter().map(|o| o.message.as_str()).collect::<Vec<_>>().join("\n");
    assert!(out.contains("FAILS=0"), "output:\n{out}");
}
