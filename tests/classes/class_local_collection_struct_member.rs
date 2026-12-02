//! §6.18, §7.2.1, §7.4, §8.25: a member of an element of a queue, fixed-size
//! array or dynamic array local to a method of a class, when the element is a
//! packed struct typedef of the class whose members are sized by the class's
//! value parameter (or by a constant of a class with no parameter), is read and
//! written at the member's own place in the element. The select took the
//! element's type from the design's parameter table, where the class's
//! parameter is absent, so a member sized by it was one bit wide. Expected
//! values are the reference simulator's.
//!
//! The type a select uses is built for the object the method runs on and
//! remembered; the second test changes everything the type depends on between
//! calls of the same method (the specialization, the object's own parameters,
//! an ancestor's binding, the class, the typedef) and expects each call to see
//! its own.
use xezim::simulate;

/// The PASS and FAIL lines the design prints.
fn verdict_lines(src: &str) -> Vec<String> {
    simulate(src, 1_000)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.trim_end().to_string())
        .filter(|m| m.starts_with("PASS") || m.starts_with("FAIL"))
        .collect()
}

#[test]
fn class_struct_collection_locals_member_select() {
    // Compiled class methods off (tier threshold 1000), then on from the first call.
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let lines = verdict_lines(SRC);
    let failed: Vec<&String> = lines.iter().filter(|l| l.starts_with("FAIL")).collect();
    assert!(failed.is_empty(), "failed checks: {failed:#?}");
    assert_eq!(lines.len(), 15 + 1, "{lines:#?}");
    assert_eq!(lines.last().map(String::as_str), Some("PASS all checks"));
}

#[test]
fn class_struct_collection_locals_member_select_follows_the_object() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let lines = verdict_lines(SRC_KEYS);
    let failed: Vec<&String> = lines.iter().filter(|l| l.starts_with("FAIL")).collect();
    assert!(failed.is_empty(), "failed checks: {failed:#?}");
    assert_eq!(lines.len(), 81 + 1, "{lines:#?}");
    assert_eq!(lines.last().map(String::as_str), Some("PASS all 81 checks"));
}

const SRC: &str = r##"
// Collections of packed-struct locals in methods of a class with a value parameter.
module top;
  class box #(int W = 8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
    function int queue_data();
      item_t q[$]; item_t v;
      v.data = 3; v.tag = 1; q.push_back(v); q.push_back(v);
      return q.size() + int'(q[1].data);
    endfunction
    function int queue_wide_data();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 1; q.push_back(v);
      return int'(q[0].data);
    endfunction
    function int queue_tag();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 9; q.push_back(v);
      return int'(q[0].tag);
    endfunction
    function int queue_write_member();
      item_t q[$]; item_t v;
      v = '0; q.push_back(v);
      q[0].data = '1;
      return int'(q[0].data);
    endfunction
    function int queue_pop();
      item_t q[$]; item_t v; item_t r;
      v.data = '1; v.tag = 0; q.push_back(v);
      r = q.pop_front();
      return int'(r.data);
    endfunction
    function int queue_back();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 0; q.push_back(v);
      return int'(q[$].data);
    endfunction
    function int fixed_data();
      item_t a[3]; item_t v;
      v.data = '1; v.tag = 0; a[2] = v;
      return int'(a[2].data);
    endfunction
    function int dyn_data();
      item_t d[]; item_t v;
      v.data = '1; v.tag = 0; d = new[2]; d[1] = v;
      return int'(d[1].data);
    endfunction
    function int assoc_data();
      item_t m[int]; item_t v;
      v.data = '1; v.tag = 0; m[7] = v;
      return int'(m[7].data);
    endfunction
    function int foreach_data();
      item_t a[2]; int s = 0;
      a[0] = '0; a[1] = '0;
      a[1].data = '1;
      foreach (a[i]) s += int'(a[i].data);
      return s;
    endfunction
    function int queue_bits();
      item_t q[$];
      return $bits(item_t);
    endfunction
    static function int static_queue_data();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 0; q.push_back(v);
      return int'(q[0].data);
    endfunction
  endclass
  class sub #(int W = 8) extends box #(W);
    function int sub_queue();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 0; q.push_back(v);
      return int'(q[0].data);
    endfunction
  endclass
  // A class with a constant and no parameter.
  class plain;
    localparam int N = 12;
    typedef struct packed { logic [N-1:0] data; logic [3:0] tag; } item_t;
    function int queue_data();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 1; q.push_back(v);
      return int'(q[0].data);
    endfunction
    function int array_data();
      item_t a[2]; item_t v;
      v.data = '1; v.tag = 1; a[1] = v;
      return int'(a[1].data);
    endfunction
  endclass
  int bad = 0;
  task automatic check(string what, int got, int expected);
    if (got === expected) $display("PASS %s", what);
    else begin bad++; $display("FAIL %s got=%0d expected=%0d", what, got, expected); end
  endtask
  initial begin
    box #(12) b = new; box #(5) c = new; sub #(6) s = new; plain pl = new;
    check("queue size and data", b.queue_data(), 5);
    check("queue wide data W=12", b.queue_wide_data(), 4095);
    check("queue wide data W=5", c.queue_wide_data(), 31);
    check("queue tag", b.queue_tag(), 9);
    check("queue member write", b.queue_write_member(), 4095);
    check("queue pop_front", b.queue_pop(), 4095);
    check("queue [$]", b.queue_back(), 4095);
    check("fixed array", b.fixed_data(), 4095);
    check("dynamic array", b.dyn_data(), 4095);
    check("assoc array", b.assoc_data(), 4095);
    check("foreach", b.foreach_data(), 4095);
    check("static queue W=12", box#(12)::static_queue_data(), 4095);
    check("derived queue", s.sub_queue(), 63);
    check("class constant, queue", pl.queue_data(), 4095);
    check("class constant, fixed array", pl.array_data(), 4095);
    if (bad == 0) $display("PASS all checks"); else $display("FAIL %0d checks", bad);
    $finish;
  end
endmodule
"##;

const SRC_KEYS: &str = r##"
// Member selects on collection locals whose element is a class struct typedef,
// with the specialization, the object and the class changing between calls
// (IEEE 1800-2023 7.2.1, 7.4, 8.25). Every check prints PASS or FAIL.
module top;
  class bx #(int W = 8);
    typedef struct packed { logic [W-1:0] data; logic [3:0] tag; } item_t;
    typedef struct packed { logic [2*W-1:0] data; logic [3:0] tag; } wide_t;
    function int bits();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 1; q.push_back(v);
      return int'(q[0].data);
    endfunction
    function int wide_bits();
      wide_t q[$]; wide_t v;
      v.data = '1; v.tag = 1; q.push_back(v);
      return int'(q[0].data);
    endfunction
    static function int static_bits();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 0; q.push_back(v);
      return int'(q[0].data);
    endfunction
  endclass
  // The typedefs of the ancestor are sized by the ancestor's parameter, bound by this class's.
  class dx #(int N = 2) extends bx #(N * 3);
    function int derived_bits();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 1; q.push_back(v);
      return int'(q[0].data);
    endfunction
    function int derived_wide_bits();
      wide_t q[$]; wide_t v;
      v.data = '1; v.tag = 1; q.push_back(v);
      return int'(q[0].data);
    endfunction
  endclass
  // Two unrelated classes with a typedef of the same name, sized by a constant.
  class pa;
    localparam int N = 3;
    typedef struct packed { logic [N-1:0] data; logic [3:0] tag; } item_t;
    static function int bits();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 0; q.push_back(v);
      return int'(q[0].data);
    endfunction
  endclass
  class pb;
    localparam int N = 9;
    typedef struct packed { logic [N-1:0] data; logic [3:0] tag; } item_t;
    static function int bits();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 0; q.push_back(v);
      return int'(q[0].data);
    endfunction
  endclass
  // Two unrelated classes whose constants are equal and whose typedefs of one name differ.
  class qa;
    localparam int N = 3;
    typedef struct packed { logic [N-1:0] data; logic [3:0] tag; } item_t;
    function int bits();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 0; q.push_back(v);
      return int'(q[0].data);
    endfunction
    static function int static_bits();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 0; q.push_back(v);
      return int'(q[0].data);
    endfunction
  endclass
  class qb;
    localparam int N = 3;
    typedef struct packed { logic [2*N:0] data; logic [3:0] tag; } item_t;
    function int bits();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 0; q.push_back(v);
      return int'(q[0].data);
    endfunction
    static function int static_bits();
      item_t q[$]; item_t v;
      v.data = '1; v.tag = 0; q.push_back(v);
      return int'(q[0].data);
    endfunction
  endclass
  // A method of a parameterized class that calls into the object.
  class user #(int Z = 1);
    function int go(bx #(12) b12, bx #(5) b5, dx #(4) d4);
      return b12.bits() + b5.bits() + d4.derived_bits();
    endfunction
  endclass

  int bad = 0;
  int checks = 0;
  task automatic check(string what, int got, int expected);
    checks++;
    if (got === expected) $display("PASS %s", what);
    else begin bad++; $display("FAIL %s got=%0d expected=%0d", what, got, expected); end
  endtask

  initial begin
    bx #(12) b12 = new; bx #(12) b12b = new; bx #(5) b5 = new; bx #(6) b6 = new;
    dx #(2) d2 = new; dx #(4) d4 = new;
    user #(1) u = new;
    qa qo_a = new; qb qo_b = new;
    // Two specializations of one class, alternating (the object's parameters and the specialization differ).
    for (int i = 0; i < 3; i++) begin
      check("W=12 object", b12.bits(), 4095);
      check("W=5 object", b5.bits(), 31);
      check("second W=12 object", b12b.bits(), 4095);
      check("W=6 object", b6.bits(), 63);
    end
    // Another typedef of the same class and specialization.
    for (int i = 0; i < 3; i++) begin
      check("wide typedef W=12", b12.wide_bits(), 16777215);
      check("narrow typedef W=12", b12.bits(), 4095);
      check("wide typedef W=5", b5.wide_bits(), 1023);
      check("narrow typedef W=5", b5.bits(), 31);
    end
    // No object: only the specialization tells the width (the narrower one is called first).
    for (int i = 0; i < 3; i++) begin
      check("static W=5", bx#(5)::static_bits(), 31);
      check("static W=12", bx#(12)::static_bits(), 4095);
    end
    // An inherited method on objects of a derived class, whose parameters differ.
    for (int i = 0; i < 3; i++) begin
      check("inherited method, N=2 (W=6)", d2.bits(), 63);
      check("inherited method, N=4 (W=12)", d4.bits(), 4095);
      check("base W=6 object", b6.bits(), 63);
    end
    // A typedef of the ancestor in a method of the derived class: the ancestor's binding.
    for (int i = 0; i < 3; i++) begin
      check("ancestor typedef, N=2 (W=6)", d2.derived_bits(), 63);
      check("ancestor typedef, N=4 (W=12)", d4.derived_bits(), 4095);
      check("ancestor wide typedef, N=2 (2W=12)", d2.derived_wide_bits(), 4095);
      check("ancestor wide typedef, N=4 (2W=24)", d4.derived_wide_bits(), 16777215);
      check("inherited wide method, N=4 (2W=24)", d4.wide_bits(), 16777215);
    end
    // Two classes with a typedef of the same name and a constant.
    for (int i = 0; i < 3; i++) begin
      check("class pa", pa::bits(), 7);
      check("class pb", pb::bits(), 511);
    end
    // Equal constants, different typedefs of one name.
    for (int i = 0; i < 3; i++) begin
      check("class qa object", qo_a.bits(), 7);
      check("class qb object", qo_b.bits(), 127);
      check("class qa static", qa::static_bits(), 7);
      check("class qb static", qb::static_bits(), 127);
    end
    // A new object each time, of alternating specializations (the same heap slot may be reused).
    for (int i = 0; i < 3; i++) begin
      automatic bx #(12) t12 = new;
      check("fresh W=12", t12.bits(), 4095);
      t12 = null;
      begin
        automatic bx #(5) t5 = new;
        check("fresh W=5", t5.bits(), 31);
      end
    end
    // From a method of another parameterized class (a caller specialization is active).
    for (int i = 0; i < 3; i++) check("through a method of a parameterized class", u.go(b12, b5, d4), 8221);
    if (bad == 0) $display("PASS all %0d checks", checks); else $display("FAIL %0d checks", bad);
    $finish;
  end
endmodule
"##;
