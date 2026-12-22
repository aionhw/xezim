//! §7.8, §7.9: an element of an associative array of unpacked structs that a
//! write creates is an entry of the array, like one a member write adds: a
//! whole-struct write (a copy from a variable, a function result, a queue,
//! array or associative element, a pattern, `foreach`, a method or another
//! handle), a whole write below the element (`ea[k].in = v`), and a member
//! write to an element of a row of a multidimensional array (`aa[i][j].f`).
//! Such writes stored the element's members but no table entry, so the first
//! member write elsewhere (`ea[k].f = v`) gave the table its first entry, and
//! `num()`, `foreach`, `exists()` and `delete()` lost every element they had
//! added before or after it. Keys new and old, integer and string (with
//! brackets, dots or empty), nested and negative; class, static, module-level
//! and local arrays. Also: §12.7.3 `foreach` variables over dimensions keyed
//! by an unpacked struct, local to their loop, and nested loops over rows of
//! static collections, whose row index is evaluated once; module arrays named
//! like a struct-keyed static; keys that calls return; loops whose body
//! waits, and a checkpoint saved inside one; keys in compiled methods. The
//! `T|` lines are Verilator 5.046's but where a test says otherwise.

use std::path::{Path, PathBuf};
use std::process::Command;

use xezim::simulate;

fn t_lines(design: &str) -> Vec<String> {
    let sim = simulate(design, 100).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.trim_end().to_string())
        .filter(|m| m.starts_with("T|"))
        .collect()
}

/// IEEE 1800 §7.2.2, §7.8, §10.9.2: copies into static and instance
/// associative rows preserve the declared type of each struct member.
#[test]
fn static_and_instance_associative_struct_writes_preserve_member_types() {
    let design = r#"
module top;
  typedef struct { bit flag; int count; byte code; } item_t;
  class store;
    item_t entries[int][int];
    static item_t shared_entries[int][int];
    static item_t patterns[int];
    static function void set();
      patterns[7] = '{1, 500, -3};
    endfunction
  endclass
  store s = new;
  item_t item = '{1, 700, -5};
  initial begin
    s.entries[3][2] = item;
    store::shared_entries[3][2] = item;
    store::set();
    $display("T|%0d %0d %0d", s.entries[3][2].flag, s.entries[3][2].count,
             s.entries[3][2].code);
    $display("T|%0d %0d %0d", store::shared_entries[3][2].flag,
             store::shared_entries[3][2].count, store::shared_entries[3][2].code);
    $display("T|%0d %0d %0d", store::patterns[7].flag, store::patterns[7].count,
             store::patterns[7].code);
  end
endmodule
"#;
    assert_eq!(t_lines(design), ["T|1 700 -5", "T|1 700 -5", "T|1 500 -3"]);
}

/// IEEE 1800 §7.2.1, §7.8.6: an associative member of a struct element
/// can create its first entry through a module, instance or static array.
#[test]
fn first_write_into_struct_elements_associative_member_creates_entry() {
    let design = r#"
module top;
  typedef struct { int id; int names[string]; } entry_t;
  class store;
    entry_t entries[int];
    static entry_t shared_entries[int];
    entry_t pending[$];
  endclass
  store s = new;
  entry_t entries[int];
  entry_t initial_entry;
  initial begin
    entries[4].names["entry"] = 11;
    s.entries[4].names["entry"] = 12;
    store::shared_entries[4].names["entry"] = 13;
    s.pending.push_back(initial_entry);
    s.pending[0].names["entry"] = 14;
    $display("T|%0d %0d", entries[4].names.exists("entry"), entries[4].names["entry"]);
    $display("T|%0d %0d", s.entries[4].names.exists("entry"), s.entries[4].names["entry"]);
    $display("T|%0d %0d", store::shared_entries[4].names.exists("entry"),
             store::shared_entries[4].names["entry"]);
    $display("T|%0d %0d", s.pending[0].names.exists("entry"), s.pending[0].names["entry"]);
  end
endmodule
"#;
    assert_eq!(t_lines(design), ["T|1 11", "T|1 12", "T|1 13", "T|1 14"]);
}

/// IEEE 1800 §7.2.1, §7.4.5, §7.8.6: copying a fixed-array element or
/// writing one of its struct leaves creates the outer associative entry.
#[test]
fn fixed_struct_member_indices_write_through_associative_elements() {
    let design = r#"
module top;
  typedef struct { int a; int b; } item_t;
  typedef struct { item_t items[2]; } row_t;
  class store;
    row_t rows[int];
    static row_t shared_rows[int];
  endclass
  store s = new;
  row_t rows[int];
  item_t item = '{3, 4};
  initial begin
    rows[8].items[0] = item;
    s.rows[8].items[0] = item;
    store::shared_rows[8].items[0] = item;
    rows[4].items[1].a = 5;
    s.rows[4].items[1].a = 6;
    store::shared_rows[4].items[1].a = 7;
    $display("T|%0d %0d %0d %0d", rows[8].items[0].a, rows[8].items[0].b,
             rows[4].items[1].a, rows.num());
    $display("T|%0d %0d %0d %0d", s.rows[8].items[0].a, s.rows[8].items[0].b,
             s.rows[4].items[1].a, s.rows.num());
    $display("T|%0d %0d %0d %0d", store::shared_rows[8].items[0].a,
             store::shared_rows[8].items[0].b, store::shared_rows[4].items[1].a,
             store::shared_rows.num());
  end
endmodule
"#;
    assert_eq!(t_lines(design), ["T|3 4 5 2", "T|3 4 6 2", "T|3 4 7 2"]);
}

const PATTERN_DESIGN: &str = r#"
typedef struct { bit expected; bit is_fatal; int max_delay; } exp_t;
typedef struct { int id; exp_t e; } outer_t;
class sb;
  exp_t ea[int];
  exp_t sa[string];
  outer_t oa[int];
  function void set_member(int k);
    ea[k].expected = 1;
  endfunction
  function void add(string k, int d);
    sa[k] = '{1, 0, d};
  endfunction
  function void dump(string tag);
    string s = "";
    foreach (ea[k]) s = {s, $sformatf(" %0d:%0d%0d/%0d", k, ea[k].expected, ea[k].is_fatal, ea[k].max_delay)};
    $display("T|%s num=%0d%s", tag, ea.num(), s);
  endfunction
endclass
module top;
  sb s = new();
  initial begin
    s.ea[6] = '{1, 0, 1};
    s.ea[2] = '{0, 0, 2};
    s.ea[2].expected = 1;
    s.dump("existing key");
    s.set_member(9);
    s.ea[6].is_fatal = 1;
    s.dump("new key");
    s.ea[4] = '{0, 1, 4};
    s.dump("pattern after");
    $display("T|exists 6=%0d 4=%0d 3=%0d", s.ea.exists(6), s.ea.exists(4), s.ea.exists(3));
    s.ea.delete(2);
    s.dump("delete");
    s.add("a", 1);
    s.add("b", 2);
    s.sa["b"].max_delay = 5;
    $display("T|sa num=%0d a=%0d b=%0d", s.sa.num(), s.sa["a"].max_delay, s.sa["b"].max_delay);
    s.oa[1] = '{10, '{0, 0, 1}};
    s.oa[2] = '{20, '{0, 0, 2}};
    s.oa[2].e.expected = 1;
    $display("T|oa num=%0d 1:%0d/%0d 2:%0d/%0d", s.oa.num(), s.oa[1].id, s.oa[1].e.expected, s.oa[2].id, s.oa[2].e.expected);
  end
endmodule
"#;

const PATTERN_EXPECTED: &[&str] = &[
    "T|existing key num=2 2:10/2 6:10/1",
    "T|new key num=3 2:10/2 6:11/1 9:10/0",
    "T|pattern after num=4 2:10/2 4:01/4 6:11/1 9:10/0",
    "T|exists 6=1 4=1 3=0",
    "T|delete num=3 4:01/4 6:11/1 9:10/0",
    "T|sa num=2 a=1 b=5",
    "T|oa num=2 1:10/0 2:20/1",
];

#[test]
fn pattern_added_struct_elements_survive_member_writes() {
    assert_eq!(t_lines(PATTERN_DESIGN), PATTERN_EXPECTED);
}

/// Each array gets keys 6 and 2 from one kind of whole-struct write, a member
/// write to key 2, then key 9 from the same kind of write.
const WRITERS_DESIGN: &str = r#"
`define CHK(nm, arr) begin string ks; ks = ""; foreach (arr[kk]) ks = {ks, $sformatf("%0d,", kk)}; $display("T|%s num=%0d keys=%s", nm, arr.num(), ks); end
typedef struct { bit expected; bit is_fatal; int max_delay; } exp_t;
class sb;
  exp_t a1[int]; exp_t a2[int]; static exp_t st[int]; exp_t a4[int]; exp_t a5[int];
  exp_t a6[int]; exp_t a7[int]; exp_t a8[int]; exp_t a9[int]; exp_t a10[int];
  exp_t a12[int]; exp_t a13[int]; exp_t a14[int]; exp_t a15[int]; exp_t a16[int];
  function exp_t mk(int d); exp_t t; t.expected = 1; t.is_fatal = 0; t.max_delay = d; return t; endfunction
  function void put(int k, exp_t x); a12[k] = x; endfunction
  function void putp(int k); a15[k] = '{1, 0, k}; endfunction
  function void putm(int k); a16[k] = mk(k); endfunction
endclass
module top;
  sb s = new(); sb t; sb o = new(); exp_t v; exp_t q[$]; exp_t arr[3]; exp_t ma[int]; exp_t src[int];
  task automatic seto(output exp_t r, input int d); r.expected = 1; r.is_fatal = 0; r.max_delay = d; endtask
  task automatic setio(inout exp_t r, input int d); r.expected = 1; r.max_delay = d; endtask
  initial begin
    v.expected = 1; v.is_fatal = 1; v.max_delay = 7;
    q.push_back('{1, 0, 4}); arr[1] = '{1, 1, 5}; ma[1] = '{0, 1, 6}; src[6] = '{1, 0, 6}; src[2] = '{1, 0, 2};
    o.a1[6] = '{1, 0, 66};
    s.a1[6] = v; s.a1[2] = v; s.a1[2].expected = 0; s.a1[9] = v;
    `CHK("varcopy", s.a1)
    s.a2[6] = s.mk(3); s.a2[2] = s.mk(4); s.a2[2].expected = 0; s.a2[9] = s.mk(5);
    `CHK("func", s.a2)
    sb::st[6] = v; sb::st[2] = '{1, 0, 2}; sb::st[2].expected = 0; sb::st[9] = v;
    `CHK("static", sb::st)
    s.a4[6] = q[0]; s.a4[2] = q[0]; s.a4[2].expected = 0; s.a4[9] = q[0];
    `CHK("queue_elem", s.a4)
    s.a5[6] = arr[1]; s.a5[2] = arr[1]; s.a5[2].expected = 0; s.a5[9] = arr[1];
    `CHK("array_elem", s.a5)
    s.a6[6] = ma[1]; s.a6[2] = ma[1]; s.a6[2].expected = 0; s.a6[9] = ma[1];
    `CHK("assoc_elem", s.a6)
    foreach (src[i]) s.a7[i] = src[i];
    s.a7[2].expected = 0; foreach (src[i]) s.a7[i + 10] = src[i];
    `CHK("foreach", s.a7)
    seto(s.a9[6], 1); seto(s.a9[2], 2); s.a9[2].expected = 0; seto(s.a9[9], 3);
    `CHK("output_arg", s.a9)
    setio(s.a10[6], 1); setio(s.a10[2], 2); s.a10[2].expected = 0; setio(s.a10[9], 3);
    `CHK("inout_arg", s.a10)
    s.put(6, v); s.put(2, v); s.a12[2].expected = 0; s.put(9, v);
    `CHK("method_copy", s.a12)
    t = s; t.a13[6] = v; t.a13[2] = v; s.a13[2].expected = 0; t.a13[9] = v;
    `CHK("other_handle", s.a13)
    s.a14[6] = o.a1[6]; s.a14[2] = o.a1[6]; s.a14[2].expected = 0; s.a14[9] = o.a1[6];
    `CHK("class_elem", s.a14)
    s.putp(6); s.putp(2); s.a15[2].expected = 0; s.putp(9);
    `CHK("method_pattern", s.a15)
    s.putm(6); s.putm(2); s.a16[2].expected = 0; s.putm(9);
    `CHK("method_func", s.a16)
    $display("T|vals %0d %0d %0d %0d %0d %0d %0d", s.a1[9].max_delay, s.a2[9].max_delay, s.a4[9].max_delay,
             s.a7[12].max_delay, s.a9[9].max_delay, s.a10[9].max_delay, s.a16[9].max_delay);
    $display("T|end");
  end
endmodule
"#;

const WRITERS_EXPECTED: &[&str] = &[
    "T|varcopy num=3 keys=2,6,9,",
    "T|func num=3 keys=2,6,9,",
    "T|static num=3 keys=2,6,9,",
    "T|queue_elem num=3 keys=2,6,9,",
    "T|array_elem num=3 keys=2,6,9,",
    "T|assoc_elem num=3 keys=2,6,9,",
    "T|foreach num=4 keys=2,6,12,16,",
    "T|output_arg num=3 keys=2,6,9,",
    "T|inout_arg num=3 keys=2,6,9,",
    "T|method_copy num=3 keys=2,6,9,",
    "T|other_handle num=3 keys=2,6,9,",
    "T|class_elem num=3 keys=2,6,9,",
    "T|method_pattern num=3 keys=2,6,9,",
    "T|method_func num=3 keys=2,6,9,",
    "T|vals 7 5 4 2 3 3 9",
    "T|end",
];

#[test]
fn whole_struct_writes_add_entries_to_class_arrays() {
    assert_eq!(t_lines(WRITERS_DESIGN), WRITERS_EXPECTED);
}

/// The same for a static class property, a module-level and a local array.
const SCOPES_DESIGN: &str = r#"
`define CHK(nm, arr) begin string ks; ks = ""; foreach (arr[kk]) ks = {ks, $sformatf("%0d,", kk)}; $display("T|%s num=%0d keys=%s", nm, arr.num(), ks); end
typedef struct { bit expected; bit is_fatal; int max_delay; } exp_t;
class sb;
  static exp_t sp[int];
  static function exp_t mk(int d); exp_t t; t.expected = 1; t.is_fatal = 0; t.max_delay = d; return t; endfunction
endclass
module top;
  exp_t v; exp_t q[$]; exp_t m1[int]; exp_t m2[int]; exp_t m3[int]; exp_t m4[int]; exp_t m6[string];
  function automatic exp_t mk(int d); exp_t t; t.expected = 1; t.is_fatal = 0; t.max_delay = d; return t; endfunction
  task automatic seto(output exp_t r, input int d); r.expected = 1; r.is_fatal = 0; r.max_delay = d; endtask
  initial begin
    v.expected = 1; v.is_fatal = 1; v.max_delay = 7;
    q.push_back('{1, 0, 4});
    m1[6] = v; m1[2] = v; m1[2].expected = 0; m1[9] = v;
    `CHK("mod_varcopy", m1)
    m2[6] = mk(3); m2[2] = mk(4); m2[2].expected = 0; m2[9] = mk(5);
    `CHK("mod_func", m2)
    m3[6] = '{1, 0, 1}; m3[2] = '{1, 0, 2}; m3[2].expected = 0; m3[9] = '{1, 0, 3};
    `CHK("mod_pattern", m3)
    m4[6] = q[0]; m4[2] = q[0]; m4[2].expected = 0; m4[9] = q[0];
    `CHK("mod_queue_elem", m4)
    sb::sp[6] = '{1, 0, 1}; sb::sp[2] = '{1, 0, 2}; sb::sp[2].expected = 0; sb::sp[9] = '{1, 0, 3};
    `CHK("static_pattern", sb::sp)
    begin
      exp_t l1[int];
      l1[6] = v; l1[2] = v; l1[2].expected = 0; l1[9] = mk(1);
      `CHK("local_varcopy", l1)
    end
    m6["a"] = v; m6["b"] = mk(2); m6["b"].expected = 0; m6["c"] = '{1, 0, 3};
    $display("T|mod_str num=%0d %0d%0d%0d", m6.num(), m6.exists("a"), m6.exists("b"), m6.exists("c"));
    $display("T|end");
  end
endmodule
"#;

const SCOPES_EXPECTED: &[&str] = &[
    "T|mod_varcopy num=3 keys=2,6,9,",
    "T|mod_func num=3 keys=2,6,9,",
    "T|mod_pattern num=3 keys=2,6,9,",
    "T|mod_queue_elem num=3 keys=2,6,9,",
    "T|static_pattern num=3 keys=2,6,9,",
    "T|local_varcopy num=3 keys=2,6,9,",
    "T|mod_str num=3 111",
    "T|end",
];

#[test]
fn whole_struct_writes_add_entries_to_static_module_and_local_arrays() {
    assert_eq!(t_lines(SCOPES_DESIGN), SCOPES_EXPECTED);
}

/// Key spellings and shapes: string keys with brackets, dots or empty, a
/// nested array, negative keys, and refilling after `delete()`.
const KEYS_DESIGN: &str = r#"
typedef struct { bit expected; bit is_fatal; int max_delay; } exp_t;
class sb;
  exp_t ea[int]; exp_t eb[int]; exp_t ec[int]; exp_t sa[string]; exp_t sc[string]; exp_t nn[int][int]; static exp_t st[int]; exp_t el[int];
  function exp_t mk(int d); exp_t t; t.expected = 1; t.is_fatal = 0; t.max_delay = d; return t; endfunction
endclass
module top;
  sb s = new(); exp_t v; exp_t ma[int];
  initial begin
    v.expected = 1; v.is_fatal = 1; v.max_delay = 7;
    s.ea[6] = v; s.ea[2] = v; s.ea[2].expected = 0;
    $display("T|varcopy num=%0d ex6=%0d", s.ea.num(), s.ea.exists(6));
    s.eb[6] = s.mk(3); s.eb[2] = s.mk(4); s.eb[2].expected = 0;
    $display("T|func num=%0d ex6=%0d", s.eb.num(), s.eb.exists(6));
    s.ec[6] = '{1,0,1}; s.ec[7] = s.ec[6]; s.ec[7].max_delay = 9;
    $display("T|elemcopy num=%0d %0d %0d", s.ec.num(), s.ec[6].max_delay, s.ec[7].max_delay);
    s.sa["x[1]"] = '{1,0,1}; s.sa["y"] = '{1,0,2}; s.sa["y"].expected = 0;
    $display("T|bracket num=%0d ex=%0d", s.sa.num(), s.sa.exists("x[1]"));
    s.sc["a.b"] = '{1,0,1}; s.sc[""] = '{1,0,3}; s.sc["y"].expected = 1;
    $display("T|dotkey num=%0d ex=%0d e=%0d", s.sc.num(), s.sc.exists("a.b"), s.sc.exists(""));
    s.nn[1][5] = '{1,0,1}; s.nn[1][6] = '{1,0,2}; s.nn[1][6].expected = 0; s.nn[2][5] = '{0,0,3};
    $display("T|nested num=%0d n1=%0d ex=%0d", s.nn.num(), s.nn[1].num(), s.nn[1].exists(5));
    sb::st[6] = '{1,0,1}; sb::st[2] = '{1,0,2}; sb::st[2].expected = 0;
    $display("T|static num=%0d", sb::st.num());
    ma[6] = '{1,0,1}; ma[2] = '{0,0,2}; ma[2].expected = 1;
    $display("T|module num=%0d", ma.num());
    s.el[-3] = '{1,0,1}; s.el[4] = '{1,0,2}; s.el[4].expected = 0; s.el.delete(); s.el[4] = '{1,0,5};
    $display("T|neg_delete num=%0d d=%0d ex=%0d", s.el.num(), s.el[4].max_delay, s.el.exists(-3));
  end
endmodule
"#;

const KEYS_EXPECTED: &[&str] = &[
    "T|varcopy num=2 ex6=1",
    "T|func num=2 ex6=1",
    "T|elemcopy num=2 1 9",
    "T|bracket num=2 ex=1",
    "T|dotkey num=3 ex=1 e=1",
    "T|nested num=2 n1=2 ex=1",
    "T|static num=2",
    "T|module num=2",
    "T|neg_delete num=1 d=5 ex=0",
];

#[test]
fn whole_struct_writes_add_entries_across_key_kinds() {
    assert_eq!(t_lines(KEYS_DESIGN), KEYS_EXPECTED);
}

/// Whole writes below an element (`ea[k].in = v`, `mo[k].arr[1] = v`), which
/// leave the element's other members at their declared defaults, next to
/// string keys with brackets, dots and quotes, nested and fixed-of-assoc
/// arrays and queues in elements.
const BELOW_DESIGN: &str = r##"
typedef struct { int a; int b; } in_t; typedef struct { int id; in_t in; in_t arr[2]; } o_t;
typedef struct { int id = 5; in_t in; } d_t;
class c; d_t da[int]; o_t ea[int]; in_t sa[string]; in_t aa[int][int]; in_t qa[int][$]; in_t fa[2][int]; static o_t st[int];
  function in_t mk(int k); mk.a = k; mk.b = k + 1; endfunction
endclass
module top;
  c h = new(); in_t v; o_t o; string s; string keys; in_t ma[string]; o_t mo[int]; in_t rd; d_t md[int];
  `define SK(XX) begin keys = ""; foreach (XX[k]) keys = {keys, $sformatf("<%s:%0d/%0d>", k, XX[k].a, XX[k].b)}; end
  `define IK(XX) begin keys = ""; foreach (XX[k]) keys = {keys, $sformatf("<%0d:%0d/%0d/%0d>", k, XX[k].id, XX[k].in.a, XX[k].arr[1].b)}; end
  initial begin
    v.a = 3; v.b = 4; o.id = 9; o.in = v; o.arr[1] = v;
    // nested whole-struct member writes, around a member write
    h.ea[1].in = v; h.ea[2].id = 7; h.ea[3].in = v; h.ea[5].in = '{5, 6}; h.ea[6].in = h.mk(8); h.ea[7] = o;
    `IK(h.ea) $display("T|ea n=%0d %s", h.ea.num(), keys);
    // awkward string keys
    h.sa["x[0]"] = v; h.sa["p.q"].a = 1; h.sa["y]"] = v; h.sa["[z"] = '{1, 2}; h.sa[""] = h.mk(4); h.sa["a b"] = v; h.sa["#1"] = v; h.sa["m[1].n"] = v;
    `SK(h.sa) $display("T|sa n=%0d %s", h.sa.num(), keys);
    s = "x[0]"; $display("T|ex %0d %0d %0d", h.sa.exists(s), h.sa.exists("x"), h.sa.exists("m[1].n")); h.sa.delete("x[0]"); h.sa.delete("m[1].n"); $display("T|del n=%0d", h.sa.num());
    ma["x[0]"] = v; ma["p"].a = 1; ma["y]"] = v; `SK(ma) $display("T|ma n=%0d %s", ma.num(), keys);
    // arrays of associative arrays
    h.aa[1][2] = v; h.aa[1][3].a = 5; h.aa[1][4] = v; h.aa[2][9] = h.mk(1); h.aa[2][8].b = 1; h.aa[2][7] = '{7, 7};
    $display("T|aa %0d %0d %0d", h.aa.num(), h.aa[1].num(), h.aa[2].num());
    h.fa[0][5] = v; h.fa[0][6].a = 1; h.fa[0][7] = v; h.fa[1][1] = v; $display("T|fa %0d %0d", h.fa[0].num(), h.fa[1].num());
    h.qa[3].push_back(v); h.qa[4].push_back('{1, 1}); h.qa[3].push_back(h.mk(2)); h.qa[3][0] = '{8, 8}; h.qa[3][1].a = 6; $display("T|qa %0d %0d %0d/%0d %0d/%0d", h.qa.num(), h.qa[3].size(), h.qa[3][0].a, h.qa[3][0].b, h.qa[3][1].a, h.qa[3][1].b);
    // static, module-level, nested
    c::st[1].in = v; c::st[2].id = 1; c::st[3] = o; $display("T|st n=%0d", c::st.num());
    mo[1].in = v; mo[2].id = 1; mo[3] = o; mo[4].arr[1] = v; `IK(mo) $display("T|mo n=%0d %s", mo.num(), keys);
    // the rest of an element a write below it adds keeps its declared defaults
    h.da[1].in = v; md[1].in = v; md[2].in.a = 1;
    $display("T|def %0d %0d %0d %0d %0d %0d", h.da[1].id, h.da[1].in.b, md[1].id, md[1].in.a, md[2].id, md.num());
    // reads and failed copies add nothing
    rd = h.mk(2); if (h.sa.exists("none")) rd = h.sa["none"]; $display("T|rd n=%0d ex=%0d", h.sa.num(), h.sa.exists("none"));
    $finish;
  end
endmodule
"##;

const BELOW_EXPECTED: &[&str] = &[
    "T|ea n=6 <1:0/3/0><2:7/0/0><3:0/3/0><5:0/5/0><6:0/8/0><7:9/3/4>",
    "T|sa n=8 <:4/5><#1:3/4><[z:1/2><a b:3/4><m[1].n:3/4><p.q:1/0><x[0]:3/4><y]:3/4>",
    "T|ex 1 0 1",
    "T|del n=6",
    "T|ma n=3 <p:1/0><x[0]:3/4><y]:3/4>",
    "T|aa 2 3 3",
    "T|fa 3 1",
    "T|qa 2 2 8/8 6/3",
    "T|st n=3",
    "T|mo n=4 <1:0/3/0><2:1/0/0><3:9/3/4><4:0/0/4>",
    "T|def 5 4 5 3 5 2",
    "T|rd n=6 ex=0",
];

#[test]
fn writes_below_an_element_add_entries() {
    assert_eq!(t_lines(BELOW_DESIGN), BELOW_EXPECTED);
}

/// The rows of a two-dimensional associative array, written by patterns,
/// copies and member writes in turn.
const ROWS_DESIGN: &str = r#"
typedef struct { int a; int b; } in_t;
class c; in_t aa[int][int]; endclass
module top;
  c h = new(); in_t v; string ks;
  `define K(XX) begin ks = ""; foreach (XX[k]) ks = {ks, $sformatf("%0d,", k)}; end
  initial begin
    v.a = 3; v.b = 4;
    h.aa[1][2] = '{1, 2}; `K(h.aa[1]) $display("T|s1 %0d %0d %s", h.aa.num(), h.aa[1].num(), ks);
    h.aa[1][3].a = 5;     `K(h.aa[1]) $display("T|s2 %0d %0d %s", h.aa.num(), h.aa[1].num(), ks);
    h.aa[1][4] = '{3, 3}; `K(h.aa[1]) $display("T|s3 %0d %0d %s", h.aa.num(), h.aa[1].num(), ks);
    h.aa[1][6] = v;       `K(h.aa[1]) $display("T|s4 %0d %0d %s", h.aa.num(), h.aa[1].num(), ks);
    h.aa[2][9] = v;       `K(h.aa[2]) $display("T|s5 %0d %0d %s", h.aa.num(), h.aa[2].num(), ks);
    h.aa[2][8].b = 1;     `K(h.aa[2]) $display("T|s6 %0d %0d %s", h.aa.num(), h.aa[2].num(), ks);
  end
endmodule
"#;

const ROWS_EXPECTED: &[&str] = &[
    "T|s1 1 1 2,",
    "T|s2 1 2 2,3,",
    "T|s3 1 3 2,3,4,",
    "T|s4 1 4 2,3,4,6,",
    "T|s5 2 1 9,",
    "T|s6 2 2 8,9,",
];

#[test]
fn rows_of_a_multidimensional_array_keep_their_entries() {
    assert_eq!(t_lines(ROWS_DESIGN), ROWS_EXPECTED);
}

/// §7.8.6: a whole-struct write whose integral key has an X or Z bit is
/// ignored, and its right-hand side still evaluated: a copy, a pattern, a
/// function result, a write below the element, through a handle, into a row
/// and into a static property. These writes went to element 0, adding it or
/// overwriting it. The expected lines follow §7.8.6: Verilator 5.046 is
/// two-state and writes element 0.
const XZ_KEY_DESIGN: &str = r#"
typedef struct { int a; int b; } s_t;
typedef struct { int id; s_t in; s_t arr [2]; } o_t;
class c;
  s_t ea [logic [3:0]];
  s_t aa [int][logic [3:0]];
  static s_t st [logic [3:0]];
endclass
module top;
  s_t w [logic [3:0]], w2 [logic [3:0]], w3 [logic [3:0]], w4 [logic [3:0]], w5 [integer];
  o_t o [logic [3:0]], o2 [logic [3:0]];
  c h; s_t v, r; int calls;
  logic [3:0] xk = 'x, zk = 4'b0z01;
  integer xi = 'x;
  function automatic s_t mk(); s_t t; calls++; t.a = 9; t.b = 9; return t; endfunction
  initial begin
    v = '{1, 2}; h = new;
    // a copy from a variable leaves the array, and its element 0, as they were
    w[1].a = 1; w[0] = '{7, 7}; w[xk] = v;
    $display("T|copy %0d %0d %0d", w.num(), w[0].a, w[0].b);
    w2[1].a = 1; w2[xk] = '{3, 3};
    $display("T|pat %0d", w2.num());
    // the right-hand side is still evaluated
    w3[1].a = 1; w3[xk] = mk();
    $display("T|func %0d calls=%0d", w3.num(), calls);
    w4[1].a = 1; w4[zk] = v;
    $display("T|z %0d", w4.num());
    w5[2] = v; w5[xi] = v;
    $display("T|integer %0d", w5.num());
    o[1].id = 1; o[xk].in = v;
    $display("T|below %0d", o.num());
    o2[1].id = 1; o2[xk].arr[1] = v;
    $display("T|belowarr %0d", o2.num());
    h.ea[1].a = 1; h.ea[xk] = v; h.ea[xk] = '{1, 1};
    $display("T|class %0d", h.ea.num());
    h.aa[1][2].a = 1; h.aa[1][xk] = v; h.aa[1][xk].a = 3;
    $display("T|row %0d %0d", h.aa.num(), h.aa[1].num());
    c::st[1].a = 1; c::st[xk] = v;
    $display("T|static %0d", c::st.num());
    foreach (w[k]) $display("T|key %0d %0d", k, w[k].a);
  end
endmodule
"#;

const XZ_KEY_EXPECTED: &[&str] = &[
    "T|copy 2 7 7",
    "T|pat 1",
    "T|func 1 calls=1",
    "T|z 1",
    "T|integer 1",
    "T|below 1",
    "T|belowarr 1",
    "T|class 1",
    "T|row 1 1",
    "T|static 1",
    "T|key 0 7",
    "T|key 1 1",
];

#[test]
fn whole_struct_writes_with_an_x_or_z_key_are_ignored() {
    assert_eq!(t_lines(XZ_KEY_DESIGN), XZ_KEY_EXPECTED);
}

/// §7.8.5: a struct written whole to an element of an array keyed by an
/// unpacked struct is the entry of that key, which `exists`, `first` and
/// `delete` find, and its members read back: a copy, a pattern, through a
/// handle, and keys holding a string with a comma, a nested struct and a
/// negative field. The write was keyed by the struct's value as one number.
/// The lines are Verilator 5.046's.
const STRUCT_KEY_DESIGN: &str = r#"
typedef struct { int a; int b; } s_t; typedef struct { int x; int y; } uk_t; typedef struct { string n; int y; } nk_t;
typedef struct { uk_t p; byte z; } nest_t;
class c; s_t cu [uk_t]; endclass
module top; s_t u [uk_t], u2 [uk_t]; s_t un [nk_t]; s_t nn [nest_t]; int pl [uk_t]; s_t v; uk_t k, k2, it; nk_t nk; nest_t ne; c h; int n;
  initial begin v = '{5, 6}; h = new; k = '{1, 2}; k2 = '{3, 4}; pl[k] = 1; pl[k2] = 2; $display("T|pl %0d", pl.num());
    u[k] = v; $display("T|u1 %0d %0d", u.num(), u.exists(k)); u[k].a = 7; $display("T|u2 %0d %0d", u.num(), u[k].b); u[k2] = '{8, 9}; $display("T|u3 %0d %0d %0d", u.num(), u.exists(k2), u[k2].a); foreach (u[i]) $write("T|u %0d,%0d=%0d\n", i.x, i.y, u[i].a);
    u2[k].a = 1; u2[k] = v; u2[k2] = v; $display("T|w %0d %0d", u2.num(), u2.exists(k2)); n = u2.first(it); $display("T|first %0d %0d", it.x, it.y); u2.delete(k2); $display("T|del %0d", u2.num());
    nk = '{"a,b", 2}; un[nk] = v; nk.y = 3; un[nk].a = 1; $display("T|un %0d %0d", un.num(), un.exists(nk)); h.cu[k] = v; h.cu[k].a = 1; h.cu[k2] = v; $display("T|cu %0d %0d", h.cu.num(), h.cu.exists(k2));
    ne.p = k; ne.z = -3; nn[ne] = v; ne.z = 4; nn[ne].a = 2; ne.z = 7; nn[ne] = '{3, 4}; $display("T|nn %0d %0d", nn.num(), nn.exists(ne));
    ne.z = -3; $display("T|neg %0d %0d %0d", nn.exists(ne), nn[ne].a, nn[ne].b); nn.delete(ne); $display("T|negdel %0d", nn.num());
    $finish; end
endmodule
"#;

const STRUCT_KEY_EXPECTED: &[&str] = &[
    "T|pl 2",
    "T|u1 1 1",
    "T|u2 1 6",
    "T|u3 2 1 8",
    "T|u 1,2=7",
    "T|u 3,4=8",
    "T|w 2 1",
    "T|first 1 2",
    "T|del 1",
    "T|un 2 1",
    "T|cu 2 1",
    "T|nn 3 1",
    "T|neg 1 5 6",
    "T|negdel 2",
];

#[test]
fn whole_struct_writes_under_a_struct_key_are_its_entry() {
    assert_eq!(t_lines(STRUCT_KEY_DESIGN), STRUCT_KEY_EXPECTED);
}

/// §7.8.5, §7.4.5: in a nested array whose second or later dimension is
/// keyed by an unpacked struct (`s_t mu [int][uk_t]`, `s_t mk [uk_t][uk_t]`,
/// `s_t m3 [int][int][uk_t]`), a row's element is named by the key, as the
/// row's declared dimension types it: a struct written whole, a pattern, a
/// member write, a read, a copied row and `delete`. The row's key was read
/// as one vector, all X, so these writes were dropped. The lines are
/// Verilator 5.046's.
const ROW_STRUCT_KEY_DESIGN: &str = r#"
typedef struct { int a; int b; } s_t;
typedef struct { int k; int n; } uk_t;
module top;
  s_t v = '{7, 8}, r;
  s_t mu [int][uk_t], mk [uk_t][uk_t], m3 [int][int][uk_t];
  uk_t k1 = '{1, 2}, k2 = '{3, 4}, k3 = '{5, 6};
  initial begin
    mu[1][k1] = v;
    $display("T|a %0d %0d %0d", mu[1].num(), mu[1][k1].a, mu[1].exists(k1));
    mu[1][k2] = '{1, 2};
    $display("T|b %0d %0d %0d", mu[1].num(), mu[1][k2].b, mu[1].exists(k2));
    mu[1][k3].a = 4;
    $display("T|c %0d %0d %0d", mu[1].num(), mu[1][k3].a, mu[1].exists(k3));
    r = mu[1][k1];
    $display("T|d %0d %0d", r.a, r.b);
    mu[2] = mu[1];
    $display("T|e %0d %0d", mu[2].num(), mu[2][k1].b);
    mu[1].delete(k2);
    $display("T|g %0d %0d %0d", mu[1].num(), mu[1].exists(k2), mu[2].num());
    mk[k1][k2] = v;
    mk[k1][k3] = '{5, 6};
    mk[k2][k1].a = 3;
    $display("T|h %0d %0d %0d %0d", mk.num(), mk[k1].num(), mk[k1][k2].b, mk[k1][k3].b);
    m3[1][2][k1] = v;
    m3[1][2][k2] = '{5, 6};
    $display("T|i %0d %0d %0d", m3[1][2].num(), m3[1][2][k1].b, m3[1][2][k2].b);
    $finish;
  end
endmodule
"#;

const ROW_STRUCT_KEY_EXPECTED: &[&str] = &[
    "T|a 1 7 1",
    "T|b 2 2 1",
    "T|c 3 4 1",
    "T|d 7 8",
    "T|e 3 8",
    "T|g 2 0 3",
    "T|h 2 2 8 6",
    "T|i 2 8 6",
];

#[test]
fn rows_keyed_by_a_struct_name_their_elements_by_the_key() {
    assert_eq!(t_lines(ROW_STRUCT_KEY_DESIGN), ROW_STRUCT_KEY_EXPECTED);
}

/// §7.8.5, §7.4.5: in a class property whose first key is an unpacked struct
/// and whose later key is a string (`ue_t m5 [uk_t][string]`), each row is
/// keyed by its own declared key type, and a row method on the property
/// (`c.m5[k].num()`, `exists`, `delete`, `foreach`) names the row the writes
/// filled. Every string key of a row was read as the struct key, so all of a
/// row's elements shared one entry, and the methods looked for the row under
/// the key's value as one number and found none. A class property with a
/// struct key below a string one (`ue_t m2 [string][uk_t][int]`) is checked
/// alongside. The lines are Verilator 5.046's.
const CLASS_ROW_STRUCT_KEY_DESIGN: &str = r#"
typedef struct { int a; int b; } uk_t;
typedef struct { int p; int q; } ue_t;
class C;
  ue_t m5 [uk_t][string];
  ue_t m2 [string][uk_t][int];
endclass
module top;
  uk_t k1, k2; string s1, s2;
  C c = new;
  initial begin
    k1.a = 1; k1.b = 2; k2.a = 3; k2.b = 4; s1 = "s1"; s2 = "s2";
    c.m5[k2][s2] = '{q: 47, p: 39};
    c.m5[k1][s2] = '{22, 64};
    c.m5[k1][s1] = '{q: 27, p: 5};
    c.m5[k1]["s3"].q = 9;
    $display("T|a %0d %0d %0d", c.m5.num(), c.m5[k1].num(), c.m5[k2].num());
    $display("T|b %0d %0d %0d %0d", c.m5[k1]["s1"].p, c.m5[k1]["s2"].q, c.m5[k2][s2].p, c.m5[k1][s1].q);
    $display("T|c %0d %0d %0d", c.m5[k1].exists("s2"), c.m5[k2].exists(s1), c.m5.exists(k2));
    begin
      int n = 0;
      foreach (c.m5[k1][s]) n += c.m5[k1][s].q;
      $display("T|d %0d", n);
    end
    c.m5[k1].delete(s2);
    $display("T|e %0d %0d", c.m5[k1].num(), c.m5[k1].exists("s2"));
    c.m2["a"][k1][3] = '{7, 8};
    c.m2["a"][k1][4] = '{q: 2, p: 1};
    c.m2["a"][k2][3].p = 6;
    $display("T|f %0d %0d %0d %0d", c.m2["a"].num(), c.m2["a"][k1].num(), c.m2["a"][k1][4].q, c.m2["a"][k2][3].p);
    $finish;
  end
endmodule
"#;

const CLASS_ROW_STRUCT_KEY_EXPECTED: &[&str] = &[
    "T|a 2 3 1",
    "T|b 5 64 39 27",
    "T|c 1 0 1",
    "T|d 100",
    "T|e 2 0",
    "T|f 2 2 2 6",
];

#[test]
fn class_rows_below_a_struct_key_take_their_own_key_type() {
    assert_eq!(
        t_lines(CLASS_ROW_STRUCT_KEY_DESIGN),
        CLASS_ROW_STRUCT_KEY_EXPECTED
    );
}

// §12.7.3, §7.8.5: a `foreach` variable over a dimension keyed by an unpacked
// struct is that key, as a variable of the key type: `i.b`, `t = i`, `m[i]`,
// a row method on `m[i]`, a nested loop over `m[i]` and a second variable
// all take it. Class properties looped in a method and at module scope; a
// queue row (`int q1 [uk_t][$]`, whose `q1[i].size()` was 0); two levels of
// struct keys. The variable read the key's spelling as a number (0), so rows
// and elements named through it were not found.
const FOREACH_CLASS_STRUCT_KEY_DESIGN: &str = r#"
module top;
  typedef struct { int a; int b; } uk_t;
  typedef struct { int x; int y; } ue_t;
  uk_t k1, k2;
  class C;
    ue_t m3 [uk_t][int];
    int n3 [uk_t][int];
    int q1 [uk_t][$];
    ue_t m1 [uk_t];
    int n1 [uk_t];
    ue_t m4 [uk_t][uk_t];
    function int f1(); f1 = 0; foreach (m3[i]) f1 += m3[i].num(); endfunction
    function int f3(); f3 = 0; foreach (q1[i]) f3 += q1[i].size(); endfunction
    function int f4(); f4 = 0; foreach (m1[i]) f4 += m1[i].x * 100 + i.b; endfunction
    function int f5(); f5 = 0; foreach (n1[i]) f5 += n1[i] * 100 + i.b; endfunction
    function int f6(); f6 = 0; foreach (m3[i]) if (m3[i].exists(4)) f6++; endfunction
    function int f7(); f7 = 0; foreach (m3[i]) foreach (m3[i][j]) f7 += j; endfunction
    function int f8(); f8 = 0; foreach (m3[i, j]) f8 += j + i.b * 100; endfunction
    function int f9(); f9 = 0; foreach (m3[i]) f9 += m3[i][4].x; endfunction
    function int fa(); fa = 0; foreach (n3[i, j]) fa += n3[i][j]; endfunction
    function int fb();
      uk_t t;
      fb = 0;
      foreach (m3[i]) begin
        t = i;
        fb += m3[t].num() * 10 + t.b;
      end
    endfunction
    function int fc(); fc = 0; foreach (m4[i, j]) fc += i.a * 100 + j.b * 10 + m4[i][j].x; endfunction
  endclass
  C c;
  int s;
  initial begin
    c = new;
    k1 = '{1, 2};
    k2 = '{1, 3};
    c.m3[k1][4].x = 5; c.m3[k2][4].x = 5; c.m3[k2][5].y = 6;
    c.n3[k1][4] = 7; c.n3[k2][4] = 8; c.n3[k2][6] = 9;
    c.q1[k1].push_back(1); c.q1[k2].push_back(2);
    c.m1[k1].x = 5; c.m1[k2].x = 5;
    c.n1[k1] = 3; c.n1[k2] = 4;
    c.m4[k1][k2].x = 1; c.m4[k2][k1].x = 2;
    $display("T|1 %0d %0d %0d %0d %0d %0d", c.f1(), c.f3(), c.f4(), c.f5(), c.f6(), c.f7());
    $display("T|2 %0d %0d %0d %0d %0d", c.f8(), c.f9(), c.fa(), c.fb(), c.fc());
    s = 0; foreach (c.m3[i]) s += c.m3[i].num() * 10 + i.b; $display("T|3 %0d", s);
    s = 0; foreach (c.m1[i]) s += c.m1[i].x + i.b; $display("T|4 %0d", s);
    $finish;
  end
endmodule
"#;

const FOREACH_CLASS_STRUCT_KEY_EXPECTED: &[&str] = &[
    "T|1 3 2 1005 705 2 13",
    "T|2 813 10 24 35 253",
    "T|3 35",
    "T|4 15",
];

#[test]
fn foreach_variables_over_class_struct_keys_hold_the_key() {
    assert_eq!(
        t_lines(FOREACH_CLASS_STRUCT_KEY_DESIGN),
        FOREACH_CLASS_STRUCT_KEY_EXPECTED
    );
}

// §12.7.3, §7.8.5, §13.5.2: the same over a subroutine's array formal, by
// `ref` and by copy (the variable did not take the key type), and over
// module arrays. §7.8.5, §7.4.5: a row of `int h3 [uk_t][int]` is one entry
// of `h3`, keyed by the struct; an element of `int g4 [uk_t][uk_t]` written
// at module scope is stored (its struct index, read as one vector, has X
// bits, and the write was dropped as one with an X key).
const FOREACH_FORMAL_MODULE_STRUCT_KEY_DESIGN: &str = r#"
module top;
  typedef struct { int a; int b; } uk_t;
  typedef struct { int x; int y; } ue_t;
  uk_t k1, k2;
  ue_t one [uk_t];
  int two [uk_t];
  ue_t g3 [uk_t][int];
  int h3 [uk_t][int];
  int g4 [uk_t][uk_t];
  int s;
  function automatic int c1(ref ue_t z [uk_t]); c1 = 0; foreach (z[i]) c1 += z[i].x * 10 + i.a + i.b; endfunction
  function automatic int c2(ue_t z [uk_t]); c2 = 0; foreach (z[i]) c2 += i.a * 10 + i.b; endfunction
  function automatic int c3(ref int z [uk_t]); c3 = 0; foreach (z[i]) c3 += i.a * 10 + i.b + z[i]; endfunction
  function automatic int c4(ref ue_t z [uk_t]);
    c4 = 0;
    foreach (z[i]) begin
      uk_t t;
      t = i;
      c4 += t.a * 10 + t.b;
    end
  endfunction
  initial begin
    k1 = '{1, 2};
    k2 = '{2, 5};
    one[k1].x = 1; one[k2].x = 5;
    two[k1] = 1; two[k2] = 2;
    $display("T|1 %0d %0d %0d %0d", c1(one), c2(one), c3(two), c4(one));
    g3[k1][4].x = 5; g3[k2][4].x = 5; g3[k2][5].x = 6;
    h3[k1][4] = 7; h3[k2][4] = 8;
    g4[k1][k2] = 1; g4[k2][k1] = 2;
    $display("T|2 %0d %0d %0d %0d %0d", h3.num(), h3[k1].num(), g4.num(), g4[k1].num(), g4[k2][k1]);
    s = 0; foreach (g3[i]) s += g3[i].num() * 10 + i.b; $display("T|3 %0d", s);
    s = 0; foreach (h3[i]) s += h3[i].num() * 10 + i.b; $display("T|4 %0d", s);
    s = 0; foreach (g3[i, j]) s += g3[i][j].x * 10 + i.b + j; $display("T|5 %0d", s);
    s = 0; foreach (g4[i, j]) s += i.a * 100 + j.b * 10 + g4[i][j]; $display("T|6 %0d", s);
    $finish;
  end
endmodule
"#;

const FOREACH_FORMAL_MODULE_STRUCT_KEY_EXPECTED: &[&str] = &[
    "T|1 70 37 40 37",
    "T|2 2 1 2 1 2",
    "T|3 37",
    "T|4 27",
    "T|5 185",
    "T|6 373",
];

#[test]
fn foreach_over_struct_keyed_formals_and_module_arrays() {
    assert_eq!(
        t_lines(FOREACH_FORMAL_MODULE_STRUCT_KEY_DESIGN),
        FOREACH_FORMAL_MODULE_STRUCT_KEY_EXPECTED
    );
}

// §7.8.5, §8.9: a row of a static property keyed by an unpacked struct
// (`static int s2 [uk_t][string]`) keeps its string keys. The row's keys
// were taken as structs too, so `s2[k].num()` and `s2[k].exists("y")` lost
// them; the static method's loop counted one per row.
const STATIC_STRUCT_KEY_ROWS_DESIGN: &str = r#"
module top;
  typedef struct { int a; int b; } uk_t;
  uk_t k1, k2;
  class C;
    static int s2 [uk_t][string];
    int m2 [uk_t][string];
    function void put(uk_t k);
      s2[k]["z"] = k.b; s2[k]["y"] = 1;
      m2[k]["z"] = k.b; m2[k]["y"] = 1;
    endfunction
    function string show(uk_t k);
      return $sformatf("%0d %0d %0d / %0d %0d %0d %0d", s2.num(), s2[k].num(),
                       s2[k].exists("y"), m2.num(), m2[k].num(), m2[k]["z"], m2[k].exists("y"));
    endfunction
    static function int st(); st = 0; foreach (s2[i]) st += s2[i].num() * 100 + i.b; endfunction
  endclass
  C c;
  initial begin
    c = new;
    k1 = '{1, 2};
    k2 = '{1, 3};
    c.put(k1);
    c.put(k2);
    $display("T|1 %s", c.show(k1));
    $display("T|2 %0d", C::st());
    $finish;
  end
endmodule
"#;

const STATIC_STRUCT_KEY_ROWS_EXPECTED: &[&str] = &["T|1 2 2 1 / 2 2 2 1", "T|2 405"];

#[test]
fn static_rows_below_a_struct_key_keep_their_keys() {
    assert_eq!(
        t_lines(STATIC_STRUCT_KEY_ROWS_DESIGN),
        STATIC_STRUCT_KEY_ROWS_EXPECTED
    );
}

// §7.8.5, §8.9: a static property keyed by an unpacked struct is keyed by it
// wherever it is named: written at module scope (`C::f3[k1][1] = 5`), read in
// a static method and looped at module scope. The key took the struct type
// only inside the class, so the two scopes named different rows.
const STATIC_STRUCT_KEY_SCOPES_DESIGN: &str = r#"
module top;
  typedef struct { int a; int b; } uk_t;
  uk_t k1, k2;
  class C;
    static int f3 [uk_t][int];
    static int f4 [uk_t][string];
    static function int st3();
      st3 = 0;
      foreach (f3[i]) begin
        uk_t t;
        t = i;
        st3 += f3[t].num() * 100 + t.b;
      end
    endfunction
    static function int st4(); st4 = 0; foreach (f4[i, j]) st4 += f4[i].num() * 100 + j.len() + f4[i].exists("s3"); endfunction
  endclass
  int s;
  initial begin
    k1 = '{1, 2};
    k2 = '{1, 3};
    C::f3[k1][1] = 5; C::f3[k1][2] = 6; C::f3[k2][1] = 7;
    C::f4[k2]["s2"] = 66; C::f4[k2]["s3"] = 1;
    $display("T|1 %0d %0d", C::st3(), C::st4());
    s = 0; foreach (C::f3[i]) s += C::f3[i].num() * 10 + i.b; $display("T|2 %0d", s);
    $display("T|3 %0d %0d %0d %0d", C::f3.num(), C::f3[k1].num(), C::f4[k2].exists("s3"), C::f3[k1][2]);
    $finish;
  end
endmodule
"#;

const STATIC_STRUCT_KEY_SCOPES_EXPECTED: &[&str] = &["T|1 305 406", "T|2 35", "T|3 2 2 1 6"];

#[test]
fn static_struct_keys_name_the_same_rows_in_every_scope() {
    assert_eq!(
        t_lines(STATIC_STRUCT_KEY_SCOPES_DESIGN),
        STATIC_STRUCT_KEY_SCOPES_EXPECTED
    );
}

// §12.7.3, §7.8, §8.9: a nested `foreach (m[i][j])` over a row of a static
// property that is an associative array of associative arrays walks that
// row's keys, in the class's methods and at module scope (`C::m[k][j]`),
// keyed by an unpacked struct or an int; a row that does not exist is
// empty. The loop walked the outer keys, binding `j` to them. A row of
// `static int f5 [uk_t][uk_t]` is keyed by the struct (`f5[k].exists(k2)`,
// `f5[k].num()`), as the class declares it.
const STATIC_NESTED_ROW_LOOPS_DESIGN: &str = r#"
module top;
  typedef struct { int a; int b; } uk_t;
  uk_t k1, k2, k3;
  class C;
    static int f4 [uk_t][string];
    static int f5 [uk_t][uk_t];
    static int f6 [int][string];
    static function void m4();
      foreach (f4[i]) foreach (f4[i][j]) $display("T|m4 %0d %0d %s %0d", i.a, i.b, j, f4[i][j]);
    endfunction
    static function int m5();
      m5 = 0;
      foreach (f5[i]) foreach (f5[i][j]) m5 += i.a * 1000 + j.b * 10 + f5[i][j];
    endfunction
    static function void m6();
      foreach (f6[i]) foreach (f6[i][j]) $display("T|m6 %0d %s", i, j);
    endfunction
  endclass
  int s;
  initial begin
    k1 = '{1, 2};
    k2 = '{3, 4};
    k3 = '{5, 6};
    C::f4[k2]["s2"] = 5;
    C::f4[k2]["s3"] = 6;
    C::f4[k1]["s1"] = 7;
    C::f5[k1][k2] = 3;
    C::f5[k2][k1] = 4;
    C::f5[k1][k1] = 5;
    C::f6[2]["s2"] = 5;
    C::f6[2]["s3"] = 6;
    C::f6[1]["s1"] = 7;
    foreach (C::f4[k2][j]) $display("T|k %s", j);
    foreach (C::f4[k3][j]) $display("T|none %s", j);
    C::m4();
    foreach (C::f4[i]) foreach (C::f4[i][j]) $display("T|o4 %0d %0d %s", i.a, i.b, j);
    s = 0;
    foreach (C::f5[i, j]) s += i.a * 1000 + j.b * 10 + C::f5[i][j];
    $display("T|5 %0d %0d %0d %0d %0d %0d", s, C::m5(), C::f5[k1].num(), C::f5[k1][k2],
             C::f5[k2].exists(k1), C::f5[k2].exists(k2));
    C::m6();
    foreach (C::f6[i]) foreach (C::f6[i][j]) $display("T|o6 %0d %s", i, j);
    $finish;
  end
endmodule
"#;

const STATIC_NESTED_ROW_LOOPS_EXPECTED: &[&str] = &[
    "T|k s2",
    "T|k s3",
    "T|m4 1 2 s1 7",
    "T|m4 3 4 s2 5",
    "T|m4 3 4 s3 6",
    "T|o4 1 2 s1",
    "T|o4 3 4 s2",
    "T|o4 3 4 s3",
    "T|5 5092 5092 2 3 1 0",
    "T|m6 1 s1",
    "T|m6 2 s2",
    "T|m6 2 s3",
    "T|o6 1 s1",
    "T|o6 2 s2",
    "T|o6 2 s3",
];

#[test]
fn nested_loops_over_rows_of_static_collections() {
    assert_eq!(
        t_lines(STATIC_NESTED_ROW_LOOPS_DESIGN),
        STATIC_NESTED_ROW_LOOPS_EXPECTED
    );
}

// §12.7.3: a loop variable is local to its loop. One named like a local, a
// formal, a property or a module variable, over a class, static or
// queue-valued array, leaves that variable as it was, through a nested loop
// of the same name, an early `return` and a recursive call in the body.
const FOREACH_SAME_NAME_DESIGN: &str = r#"
module top;
  typedef struct { int a; byte b; } uk_t;
  function automatic uk_t mk(int a, int b); uk_t t; t.a = a; t.b = b; return t; endfunction
  class C;
    int cp [uk_t];
    int cn [uk_t][int];
    int cq [uk_t][$];
    static int sp [uk_t];
    static int sn [uk_t][int];
    uk_t k;
    function void fill();
      uk_t t;
      t = mk(3, 1);
      cp[t] = 1; cn[t][7] = 1; cq[t].push_back(1); sp[t] = 1; sn[t][7] = 1;
    endfunction
    // a formal
    function int arg(uk_t k);
      int n = 0;
      foreach (cp[k]) n++;
      foreach (cn[k, j]) n++;
      foreach (cq[k, j]) n++;
      foreach (sp[k]) n++;
      foreach (sn[k, j]) n++;
      return k.a * 100 + k.b * 10 + n;
    endfunction
    // a local
    function int loc();
      uk_t k;
      int n = 0;
      k.a = 42; k.b = 9;
      foreach (cp[k]) n++;
      foreach (cq[k, j]) n++;
      foreach (sn[k, j]) n++;
      return k.a * 100 + k.b * 10 + n;
    endfunction
    // a property
    function int prp();
      int n = 0;
      k.a = 42; k.b = 9;
      foreach (cn[k, j]) n++;
      foreach (sp[k]) n++;
      return k.a * 100 + k.b * 10 + n + peek();
    endfunction
    function int peek(); return k.a * 10000; endfunction
    // a property read from a method called in the body
    function int prp_body();
      int n = 0;
      k.a = 7; k.b = 1;
      foreach (cp[k]) n += peek();
      return n;
    endfunction
    // a nested loop rebinding the same name
    function int nst();
      int n = 0;
      cp[mk(5, 2)] = 1;
      foreach (cp[k]) begin
        foreach (sp[k]) n += k.a;
        n += k.a * 10 + k.b;
      end
      return n;
    endfunction
    // an early return, and a recursive call inside the loop
    function int early();
      foreach (cp[k]) if (k.b == 2) return k.a;
      return -1;
    endfunction
    function int rec(int d);
      int n = 0;
      if (d == 0) return 0;
      foreach (cp[k]) begin
        n += k.a;
        n += rec(d - 1);
        n += k.b;
      end
      return n;
    endfunction
  endclass
  uk_t k;
  int n;
  C c;
  initial begin
    c = new;
    c.fill();
    $display("T|1 %0d %0d %0d", c.arg(mk(42, 9)), c.loc(), c.prp());
    $display("T|2 %0d", c.prp_body());
    // a module variable
    k.a = 42; k.b = 9; n = 0;
    foreach (c.cn[k, j]) n++;
    foreach (C::sp[k]) n++;
    foreach (c.cq[k, j]) n++;
    $display("T|3 %0d", k.a * 100 + k.b * 10 + n);
    $display("T|4 %0d", c.nst());
    $display("T|5 %0d %0d %0d %0d", c.early(), c.rec(1), c.rec(2), c.rec(3));
    $finish;
  end
endmodule
"#;

const FOREACH_SAME_NAME_EXPECTED: &[&str] = &[
    "T|1 4295 4293 424292",
    "T|2 70000",
    "T|3 4293",
    "T|4 89",
    "T|5 5 11 33 77",
];

#[test]
fn struct_key_loop_variables_leave_same_named_variables_alone() {
    assert_eq!(
        t_lines(FOREACH_SAME_NAME_DESIGN),
        FOREACH_SAME_NAME_EXPECTED
    );
}

// §8.9, §6.20: a module array named like a class static keyed by an
// unpacked struct keeps its own key type and shape.
const STATIC_NAMED_MODULE_ARRAY_DESIGN: &str = r#"
module top;
  typedef struct { int a; byte b; } uk_t;
  class S;
    static int mi [uk_t];
    static int mj [uk_t][uk_t];
    static int ms [uk_t];
  endclass
  int mi [int];
  int mj [int][int];
  int ms [string];
  int s;
  string t;
  initial begin
    mi[4] = 1; mi[2] = 2;
    s = 0;
    foreach (mi[k]) s = s * 10 + k;
    $display("T|1 %0d %0d %0d %0d", s, mi.num(), mi[2], mi.exists(4));
    mj[4][1] = 1; mj[2][3] = 2;
    s = 0;
    foreach (mj[k, j]) s = s * 100 + k * 10 + j;
    $display("T|2 %0d %0d %0d %0d", s, mj.num(), mj[2][3], mj[4].num());
    ms["x"] = 1; ms["ab"] = 2;
    t = "";
    foreach (ms[k]) t = {t, k, ";"};
    $display("T|3 %s %0d %0d", t, ms.num(), ms["ab"]);
    $finish;
  end
endmodule
"#;

const STATIC_NAMED_MODULE_ARRAY_EXPECTED: &[&str] =
    &["T|1 24 2 2 1", "T|2 2341 2 2 1", "T|3 ab;x; 2 2"];

#[test]
fn module_arrays_named_like_struct_keyed_statics_keep_their_keys() {
    assert_eq!(
        t_lines(STATIC_NAMED_MODULE_ARRAY_DESIGN),
        STATIC_NAMED_MODULE_ARRAY_EXPECTED
    );
}

// §7.8.5, §7.4.5: a key a call returns, as the outer key, the inner key or
// both, names the element it keys, before any write made the row.
const CALL_KEYED_ROWS_DESIGN: &str = r#"
module top;
  typedef struct { int a; byte b; } uk_t;
  function automatic uk_t mk(int a, int b); uk_t t; t.a = a; t.b = b; return t; endfunction
  int g [uk_t][uk_t];
  int h [uk_t][uk_t];
  int w [uk_t][uk_t];
  uk_t p, q;
  initial begin
    // both keys calls
    g[mk(1, 1)][mk(2, 2)] = 5;
    g[mk(1, 1)][mk(0, 2)] = 6;
    $display("T|1 %0d %0d %0d %0d", g.num(), g[mk(1, 1)].num(), g[mk(1, 1)][mk(2, 2)], g[mk(1, 1)][mk(0, 2)]);
    // a call as the outer key
    q = mk(3, 3);
    h[mk(1, 1)][q] = 7;
    q = mk(4, 4);
    h[mk(2, 1)][q] = 8;
    $display("T|2 %0d %0d %0d", h.num(), h[mk(1, 1)][mk(3, 3)], h[mk(2, 1)][mk(4, 4)]);
    // a call as the inner key
    p = mk(1, 1);
    w[p][mk(2, 2)] = 9;
    w[p][mk(0, 2)] = 10;
    $display("T|3 %0d %0d %0d %0d", w.num(), w[p].num(), w[p][mk(2, 2)], w[p][mk(0, 2)]);
    $finish;
  end
endmodule
"#;

const CALL_KEYED_ROWS_EXPECTED: &[&str] = &["T|1 1 2 5 6", "T|2 2 7 8", "T|3 1 2 9 10"];

#[test]
fn calls_as_keys_of_struct_keyed_rows_name_their_elements() {
    assert_eq!(t_lines(CALL_KEYED_ROWS_DESIGN), CALL_KEYED_ROWS_EXPECTED);
}

// §12.7.3, §11.4.1: the row a nested `foreach (m[f()][j])` walks is selected
// once, so `f()` runs once. Verilator 5.046 calls it once per pass and walks
// the row the last call selects; these lines follow the LRM.
const FOREACH_ROW_CALL_ONCE_DESIGN: &str = r#"
module top;
  typedef struct { int a; byte b; } uk_t;
  function automatic uk_t mk(int a, int b); uk_t t; t.a = a; t.b = b; return t; endfunction
  class S;
    static int q [int][int];
    static int r [uk_t][int];
  endclass
  int calls = 0, s;
  function automatic int ck(); calls++; return calls; endfunction
  function automatic int c1(); calls++; return 1; endfunction
  function automatic uk_t cs(); calls++; return mk(1, 1); endfunction
  int g [int][int];
  initial begin
    S::q[1][3] = 5; S::q[1][4] = 5; S::q[2][7] = 5; S::q[3][9] = 5;
    s = 0;
    foreach (S::q[ck()][j]) s = s * 10 + j;
    $display("T|1 %0d %0d", s, calls);
    calls = 0; s = 0;
    foreach (S::q[c1()][j]) s = s * 10 + j;
    $display("T|2 %0d %0d", s, calls);
    S::r[mk(1, 1)][3] = 5; S::r[mk(1, 1)][4] = 5; S::r[mk(2, 1)][7] = 5;
    calls = 0; s = 0;
    foreach (S::r[cs()][j]) s += j;
    $display("T|3 %0d %0d", s, calls);
    g[1][3] = 5; g[1][4] = 5; g[2][7] = 5;
    calls = 0; s = 0;
    foreach (g[c1()][j]) s = s * 10 + j;
    $display("T|4 %0d %0d", s, calls);
    $finish;
  end
endmodule
"#;

const FOREACH_ROW_CALL_ONCE_EXPECTED: &[&str] = &["T|1 34 1", "T|2 34 1", "T|3 7 1", "T|4 34 1"];

#[test]
fn a_nested_loop_row_index_is_evaluated_once() {
    assert_eq!(
        t_lines(FOREACH_ROW_CALL_ONCE_DESIGN),
        FOREACH_ROW_CALL_ONCE_EXPECTED
    );
}

// §12.7.3, §9.4.3: a loop whose body waits binds its variable to each key in
// the process that runs it: a task forked twice, a class task with a local
// of the same name, exits by `return`, `disable` and `break`, a loop forked
// off with `join_none`, and a key with a string member. The variable of the
// same name outside keeps its members, and a continuous assignment that
// reads one sees none of the loop's values.
const WAITING_LOOPS_DESIGN: &str = r#"
module top;
  typedef struct { int a; byte b; } uk_t;
  typedef struct { string s; uk_t u; } nk_t;
  function automatic uk_t mk(int a, int b); uk_t t; t.a = a; t.b = b; return t; endfunction
  function automatic nk_t mn(string s, int a, int b); nk_t t; t.s = s; t.u.a = a; t.u.b = b; return t; endfunction
  class C;
    int cp [uk_t];
    task walk(int d, string tag, ref string l);
      uk_t k; k.a = d * 100; k.b = 7;
      foreach (cp[k]) begin #d l = {l, $sformatf("%s%0d.%0d ", tag, k.a, k.b)}; end
      l = {l, $sformatf("%s=%0d.%0d ", tag, k.a, k.b)};
    endtask
  endclass
  int h [uk_t]; int hn [nk_t]; uk_t k; nk_t nk; string l, l1, l2; int o, w;
  C c;
  assign w = k.a + 1;
  task automatic walk(int d, string tag);
    foreach (h[k]) begin #d l = {l, $sformatf("%s%0d.%0d ", tag, k.a, k.b)}; end
    l = {l, $sformatf("%s=%0d ", tag, k.a)};
  endtask
  task automatic r1(); uk_t k; k.a = 60; k.b = 61;
    foreach (h[k]) begin #1 if (k.a == 3) return; l = {l, $sformatf("r%0d ", k.a)}; end
  endtask
  task automatic r2(output int o); uk_t k; k.a = 60; k.b = 61;
    begin : blk foreach (h[k]) begin #1 if (k.a == 3) disable blk; l = {l, $sformatf("d%0d ", k.a)}; end end
    o = k.a * 100 + k.b;
  endtask
  initial begin
    k.a = 50; k.b = 51; h[mk(1, 2)] = 1; h[mk(3, 4)] = 1; h[mk(5, 6)] = 1;
    c = new; c.cp[mk(1, 2)] = 1; c.cp[mk(3, 4)] = 1;
    #1 foreach (h[k]) begin #1 l = {l, $sformatf("%0d.%0d/%0d ", k.a, k.b, w)}; end
    $display("T|1 %s| %0d %0d %0d", l, k.a, k.b, w);
    l = ""; fork walk(2, "x"); walk(5, "y"); join
    $display("T|2 %s| %0d %0d", l, k.a, k.b);
    fork c.walk(2, "x", l1); c.walk(3, "y", l2); join
    $display("T|3 %s| %s", l1, l2);
    l = ""; r1(); r2(o);
    begin : mb foreach (h[k]) begin #1 if (k.a == 5) disable mb; l = {l, $sformatf("m%0d ", k.a)}; end end
    foreach (h[k]) begin #1 if (k.a == 3) break; l = {l, $sformatf("b%0d ", k.a)}; end
    $display("T|4 %s| %0d %0d %0d", l, o, k.a, k.b);
    l = ""; fork begin foreach (h[k]) begin #2 l = {l, $sformatf("f%0d ", k.b)}; end end join_none
    #1 l = {l, $sformatf("p%0d ", k.b)}; wait fork;
    $display("T|5 %s| %0d", l, k.b);
    nk.s = "out"; nk.u.a = 1; hn[mn("ab", 1, 2)] = 1; hn[mn("zz", 4, 5)] = 2; l = "";
    foreach (hn[nk]) begin l = {l, nk.s}; #1 l = {l, $sformatf("%0d%0d ", nk.u.a, nk.u.b)}; end
    $display("T|6 %s| %s %0d", l, nk.s, nk.u.a);
  end
endmodule
"#;

const WAITING_LOOPS_EXPECTED: &[&str] = &[
    "T|1 1.2/51 3.4/51 5.6/51 | 50 51 51",
    "T|2 x1.2 x3.4 y1.2 x5.6 x=50 y3.4 y5.6 y=50 | 50 51",
    "T|3 x1.2 x3.4 x=200.7 | y1.2 y3.4 y=300.7",
    "T|4 r1 d1 m1 m3 b1 | 6061 50 51",
    "T|5 p51 f2 f4 f6 | 51",
    "T|6 ab12 zz45 | out 1",
];

#[test]
fn loops_whose_body_waits_bind_struct_keys_in_their_own_process() {
    assert_eq!(t_lines(WAITING_LOOPS_DESIGN), WAITING_LOOPS_EXPECTED);
}

/// Run `design` with xezim and `args`: (its `R ` lines, stderr).
fn run_r_lines(design: &Path, args: &[&str]) -> (Vec<String>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--no-cache")
        .args(args)
        .arg(design)
        .output()
        .expect("run xezim");
    let lines = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("R "))
        .map(str::to_string)
        .collect();
    (lines, String::from_utf8_lossy(&out.stderr).into_owned())
}

// Annex D, §12.7.3: a checkpoint saved while two such loops wait, one in a
// task with a local of the same name and one beside a module variable of the
// same name, restores both: the restored run walks the keys left and then
// prints the outer variables' own values.
const WAITING_LOOP_CHECKPOINT_DESIGN: &str = r#"
module top;
  typedef struct { int a; byte b; } uk_t;
  function automatic uk_t mk(int a, int b); uk_t t; t.a = a; t.b = b; return t; endfunction
  int h [uk_t]; uk_t k;
  task automatic walk();
    uk_t k; k.a = 70; k.b = 71;
    foreach (h[k]) begin #10 $display("R t %0t %0d %0d", $time, k.a, k.b); end
    $display("R t end %0d %0d", k.a, k.b);
  endtask
  initial begin
    k.a = 50; k.b = 51; h[mk(1, 2)] = 1; h[mk(3, 4)] = 1; h[mk(5, 6)] = 1;
    fork walk(); join_none
    #5 foreach (h[k]) begin #10 $display("R m %0t %0d %0d", $time, k.a, k.b); end
    $display("R m end %0d %0d", k.a, k.b);
  end
endmodule
"#;

#[test]
fn a_checkpoint_inside_loops_over_struct_keys_restores_them() {
    let d: PathBuf =
        std::env::temp_dir().join(format!("xezim_ckpt_struct_key_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("tb.sv");
    std::fs::write(&f, WAITING_LOOP_CHECKPOINT_DESIGN).unwrap();
    let ck = d.join("c.ckpt");
    let (full, _) = run_r_lines(&f, &[]);
    let spec = format!("22ns,{}", ck.display());
    let (_, err) = run_r_lines(&f, &["--save-at", &spec]);
    assert!(err.contains("saved"), "{err}");
    let (restored, err) = run_r_lines(&f, &["--restore", ck.to_str().unwrap()]);
    let _ = std::fs::remove_dir_all(&d);
    assert_eq!(
        full,
        [
            "R t 10 1 2",
            "R m 15 1 2",
            "R t 20 3 4",
            "R m 25 3 4",
            "R t 30 5 6",
            "R t end 70 71",
            "R m 35 5 6",
            "R m end 50 51",
        ]
    );
    assert!(err.contains("restored"), "{err}");
    assert_eq!(
        restored,
        [
            "R m 25 3 4",
            "R t 30 5 6",
            "R t end 70 71",
            "R m 35 5 6",
            "R m end 50 51",
        ],
        "{err}"
    );
}

/// The `T|` lines of `design` run by xezim with `env` set.
fn t_lines_with(tag: &str, design: &str, env: &[(&str, &str)]) -> Vec<String> {
    let d = std::env::temp_dir().join(format!("xezim_struct_key_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("top.sv");
    std::fs::write(&f, design).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--no-cache", "-s", "top"]).arg(&f);
    cmd.env_remove("XEZIM_COMPILE_METHODS")
        .env_remove("XEZIM_METHOD_TIER");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&d);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("T|"))
        .map(|l| l.trim_end().to_string())
        .collect()
}

/// `design` prints `expected` whether its methods are compiled once hot (the
/// default), compiled on their first call, or interpreted.
fn check_every_method_tier(tag: &str, design: &str, expected: &[&str]) {
    for (mode, env) in [
        ("default", &[][..]),
        ("tier0", &[("XEZIM_METHOD_TIER", "0")][..]),
        ("interp", &[("XEZIM_COMPILE_METHODS", "0")][..]),
    ] {
        let got = t_lines_with(&format!("{tag}_{mode}"), design, env);
        assert_eq!(got, expected, "{tag} ({mode})");
    }
}

// §7.8.5, §7.9, §11.4.1: a compiled method keys an array of unpacked-struct
// keys by the key's members, as the interpreter does: writes, reads,
// compound assignments, `exists()` and `delete()`, with a call or a local as
// the key, on a class and a static property. It keyed them by the key's
// value as one number, so the elements it wrote were no struct key to
// `foreach` and the interpreter, and its reads and `exists()` missed theirs.
const COMPILED_KEYS_DESIGN: &str = r#"
module top;
  typedef struct { int a; byte b; } uk_t;
  function automatic uk_t mk(int a, int b); uk_t t; t.a = a; t.b = b; return t; endfunction
  class C;
    int cp [uk_t]; static int sp [uk_t];
    function void w1(int a, int v); cp[mk(a, -a)] = v; endfunction
    function void w2(int a, int v); uk_t t; t = mk(a, a); cp[t] = v; endfunction
    function void w3(int a, int v); sp[mk(a, -a)] = v; endfunction
    function void w4(int a, int v); uk_t t; t = mk(a, a); sp[t] = v; endfunction
    function int r1(int a); return cp[mk(a, -a)]; endfunction
    function int r2(int a); uk_t t; t = mk(a, a); return cp[t]; endfunction
    function int r3(int a); return sp[mk(a, -a)]; endfunction
    function int r4(int a); uk_t t; t = mk(a, a); return sp[t]; endfunction
    function int e1(int a); return cp.exists(mk(a, -a)); endfunction
    function int e2(int a); uk_t t; t = mk(a, a); return cp.exists(t); endfunction
    function int e3(int a); return sp.exists(mk(a, -a)); endfunction
    function int e4(int a); uk_t t; t = mk(a, a); return sp.exists(t); endfunction
    function void c1(int a); cp[mk(a, -a)] += 100; endfunction
    function void c2(int a); uk_t t; t = mk(a, a); cp[t]++; endfunction
    function void c3(int a); sp[mk(a, -a)] *= 3; endfunction
    function void c4(int a); uk_t t; t = mk(a, a); sp[t] -= 1; endfunction
    function void d1(int a); cp.delete(mk(a, -a)); endfunction
    function void d2(int a); uk_t t; t = mk(a, a); sp.delete(t); endfunction
  endclass
  C c; int s;
  initial begin
    c = new;
    for (int i = 1; i <= 40; i++) begin c.w1(i, i); c.w2(i, 2 * i); c.w3(i, 3 * i); c.w4(i, 4 * i); end
    $display("T|w %0d %0d %0d %0d %0d %0d", c.cp.num(), C::sp.num(), c.cp[mk(7, -7)], c.cp[mk(7, 7)], C::sp[mk(7, -7)], C::sp[mk(7, 7)]);
    s = 0; for (int i = 1; i <= 40; i++) s += c.r1(i) + 10 * c.r2(i) + 100 * c.r3(i) + 1000 * c.r4(i);
    $display("T|r %0d", s);
    s = 0; for (int i = 1; i <= 41; i++) s += c.e1(i) + 10 * c.e2(i) + 100 * c.e3(i) + 1000 * c.e4(i);
    $display("T|e %0d", s);
    for (int i = 1; i <= 40; i++) begin c.c1(i); c.c2(i); c.c3(i); c.c4(i); end
    $display("T|c %0d %0d %0d %0d", c.cp[mk(7, -7)], c.cp[mk(7, 7)], C::sp[mk(7, -7)], C::sp[mk(7, 7)]);
    for (int i = 1; i <= 40; i += 2) begin c.d1(i); c.d2(i); end
    $display("T|d %0d %0d %0d %0d", c.cp.num(), C::sp.num(), c.cp.exists(mk(3, -3)), C::sp.exists(mk(3, 3)));
    s = 0; foreach (c.cp[k]) s += k.a * k.b; $display("T|k %0d", s);
  end
endmodule
"#;

const COMPILED_KEYS_EXPECTED: &[&str] = &[
    "T|w 80 80 7 14 21 28",
    "T|r 3543220",
    "T|e 44440",
    "T|c 107 15 63 27",
    "T|d 60 60 0 0",
    "T|k 10660",
];

#[test]
fn compiled_methods_key_struct_keyed_properties_by_their_members() {
    check_every_method_tier("ops", COMPILED_KEYS_DESIGN, COMPILED_KEYS_EXPECTED);
}

// The same for a key that nests a struct and holds a packed struct, a key
// with a string member, and loops over two such arrays nested in a method.
const COMPILED_NESTED_KEYS_DESIGN: &str = r#"
module top;
  typedef struct { int a; byte b; } uk_t;
  typedef struct packed { logic [3:0] h, l; } pk_t;
  typedef struct { uk_t u; shortint z; pk_t p; } nk_t;
  function automatic uk_t mk(int a, int b); uk_t t; t.a = a; t.b = b; return t; endfunction
  function automatic nk_t mn(int a, int b, int z, int p); nk_t t; t.u.a = a; t.u.b = b; t.z = z; t.p = p; return t; endfunction
  class C;
    int cn [nk_t]; static int sn [nk_t];
    int cp [uk_t]; static int sp [uk_t];
    function int g(int a);
      nk_t t; int n = 0;
      t = mn(a, a + 1, 2 * a, 8'h5a);
      cn[t] = a; cn[mn(a, 1, 2, 3)] += 10; cn[t] *= 3;
      sn[mn(a, 4, 5, 6)] = 10; sn[mn(a, 4, 5, 6)] -= a;
      if (cn.exists(mn(a, a + 1, 2 * a, 8'h5a))) n += 100;
      if (sn.exists(mn(a, 4, 5, 6))) n += 1000;
      foreach (cn[k]) n += k.u.b + k.z;
      return n;
    endfunction
    function void fill(); uk_t t; t = mk(3, 1); cp[t] = 1; sp[t] = 1; endfunction
    function int f(); int n = 0; cp[mk(5, 2)] = 1; foreach (cp[k]) begin foreach (sp[k]) n += k.a; n += k.a * 10 + k.b; end return n; endfunction
  endclass
  C c;
  initial begin
    c = new;
    for (int i = 1; i <= 2; i++) $display("T|g %0d", c.g(i));
    foreach (c.cn[k]) $display("T|cn %0d %0d %0d %h = %0d", k.u.a, k.u.b, k.z, k.p, c.cn[k]);
    foreach (C::sn[k]) $display("T|sn %0d %0d %0d %h = %0d", k.u.a, k.u.b, k.z, k.p, C::sn[k]);
    c.fill(); $display("T|f %0d", c.f());
  end
endmodule
"#;

const COMPILED_NESTED_KEYS_EXPECTED: &[&str] = &[
    "T|g 1107",
    "T|g 1117",
    "T|cn 1 1 2 03 = 10",
    "T|cn 1 2 2 5a = 3",
    "T|cn 2 1 2 03 = 10",
    "T|cn 2 3 4 5a = 6",
    "T|sn 1 4 5 06 = 9",
    "T|sn 2 4 5 06 = 8",
    "T|f 89",
];

const COMPILED_STRING_MEMBER_KEYS_DESIGN: &str = r#"
module top;
  typedef struct { string s; int a; } sk_t;
  function automatic sk_t ms(string s, int a); sk_t t; t.s = s; t.a = a; return t; endfunction
  class C;
    int cs [sk_t];
    function int g(int a);
      sk_t t; int n = 0;
      t = ms("ab", a);
      cs[t] = a; cs[ms("zz", a)] += 10; cs[t] *= 3;
      if (cs.exists(ms("ab", a))) n += 100;
      foreach (cs[k]) n += k.a;
      return n;
    endfunction
  endclass
  C c;
  initial begin
    c = new;
    for (int i = 1; i <= 2; i++) $display("T|g %0d", c.g(i));
    foreach (c.cs[k]) $display("T|cs %s %0d = %0d", k.s, k.a, c.cs[k]);
  end
endmodule
"#;

const COMPILED_STRING_MEMBER_KEYS_EXPECTED: &[&str] = &[
    "T|g 102",
    "T|g 106",
    "T|cs ab 1 = 3",
    "T|cs ab 2 = 6",
    "T|cs zz 1 = 10",
    "T|cs zz 2 = 10",
];

#[test]
fn compiled_methods_key_nested_and_string_member_struct_keys() {
    check_every_method_tier(
        "nested",
        COMPILED_NESTED_KEYS_DESIGN,
        COMPILED_NESTED_KEYS_EXPECTED,
    );
    check_every_method_tier(
        "string",
        COMPILED_STRING_MEMBER_KEYS_DESIGN,
        COMPILED_STRING_MEMBER_KEYS_EXPECTED,
    );
}
