//! IEEE 1800-2023 §7.8, §7.8.2, §7.8.4: a store into an associative array
//! reached through a class handle (`h.a[k] = v`) keeps its entry whatever the
//! key's size. The key was first taken as an array index, so the store was
//! dropped when the key did not fit 64 bits: a string over 8 characters, or a
//! wide integral value (issue #2657). An index that does not fit still selects
//! nothing in an array that has an index (§7.4.5, §11.5.1). the reference run
//! prints the expected lines of the keyed stores.

use std::process::Command;

/// Run `src` (top module `top`) and return the lines that start with `T `.
fn run_lines(tag: &str, src: &str, env: &[(&str, &str)]) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("xezim_aalongkey_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join("top.sv");
    std::fs::write(&sv, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd
        .args(["--no-cache", "-s", "top"])
        .arg(&sv)
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    text.lines()
        .filter_map(|l| l.strip_prefix("T "))
        .map(str::to_string)
        .collect()
}

/// Methods interpreted, compiled on the first call, and as run by default.
fn check(tag: &str, src: &str, want: &[&str]) {
    for (mode, env) in [
        ("default", vec![]),
        ("t0", vec![("XEZIM_METHOD_TIER", "0")]),
        ("interp", vec![("XEZIM_COMPILE_METHODS", "0")]),
    ] {
        let got = run_lines(&format!("{tag}_{mode}"), src, &env);
        assert_eq!(got, want, "{tag} ({mode})");
    }
}

/// §7.8.2: 8 characters fill 64 bits; the ninth lost the entry.
#[test]
fn ninth_key_character_keeps_the_entry() {
    let src = r#"
class C; int a [string]; endclass
module top;
  C c;
  function automatic void put(string k, int v); c.a[k] = v; endfunction
  initial begin
    c = new;
    put("12345678", 1);
    put("123456789", 2);
    $display("T num %0d", c.a.num());
    foreach (c.a[k]) $display("T %s = %0d", k, c.a[k]);
    $finish;
  end
endmodule
"#;
    check("ninth", src, &["num 2", "12345678 = 1", "123456789 = 2"]);
}

/// §7.8.2, §11.4.1, §11.4.2: a counter per name, the shape of a seed table: a
/// lost entry made every call return the first value.
#[test]
fn a_counter_per_long_name_advances() {
    let src = r#"
class Table; int unsigned seed [string]; int unsigned count [string]; endclass
module top;
  Table by_type [string];
  function automatic int unsigned next_seed(string kind, string name);
    if (!by_type.exists(kind)) by_type[kind] = new;
    if (!by_type[kind].seed.exists(name)) begin
      by_type[kind].seed[name] = 100;
      by_type[kind].count[name] = 0;
    end
    by_type[kind].seed[name] = by_type[kind].seed[name] + by_type[kind].count[name];
    by_type[kind].count[name]++;
    return by_type[kind].seed[name];
  endfunction
  initial begin
    for (int i = 0; i < 4; i++)
      $display("T %0d %0d", next_seed("transaction", "top.agent.request"), next_seed("t", "u"));
    $finish;
  end
endmodule
"#;
    check(
        "counter",
        src,
        &["100 100", "101 101", "103 103", "106 106"],
    );
}

/// §7.8.2, §7.9, §11.4: each way to write an entry, and each method that reads
/// one, for a short and a long string key.
#[test]
fn every_store_form_takes_a_long_string_key() {
    let src = r#"
class E; int f; int a [string]; int x [4]; endclass
class C;
  int a [string]; string s [string]; real r [string]; bit [7:0] v [string];
  bit [95:0] w [string]; E e [string]; int m [string][int]; int b [string];
  static int st [string];
  function void meth(string k); a[k] = 1; this.a[k]++; st[k] = 4; a[k] += st[k]; endfunction
endclass
module top;
  C c; E held;
  function automatic void bump(ref int x); x += 40; endfunction
  function automatic void set(output int x); x = 33; endfunction
  task automatic late(C h, string k); #1 h.a[k] = 11; endtask
  task automatic timed(string k);
    c.a.delete();
    fork late(c, k); #2 c.a[{k, "2"}] = 12; join
    $display("T fork %0d %0d num %0d", c.a[k], c.a[{k, "2"}], c.a.num());
  endtask
  function automatic void forms(string k);
    automatic C h = c;
    string i;
    int found;
    c.a.delete(); c.b.delete();
    h.a[k] = 5; c.a[k] += 2; c.a[k]++; $display("T compound %0d", c.a[k]);
    bump(c.a[k]); $display("T ref %0d", c.a[k]);
    set(c.a[k]); $display("T output %0d", c.a[k]);
    c.s[k] = "text"; c.s[k] = {c.s[k], "s"}; $display("T string %s", c.s[k]);
    c.r[k] = 2.5; $display("T real %0.2f", c.r[k]);
    c.v[k] = 8'h5a; c.v[k][3:0] = 4'h1; $display("T part-select %h", c.v[k]);
    c.w[k] = 96'h9_0000_0000_0000_0001; $display("T wide %h", c.w[k]);
    held = new; held.f = 6; c.e[k] = held; $display("T handle %0d", c.e[k].f);
    c.e[k] = new; c.e[k].a[k] = 8; c.e[k].x[2] = 9;
    $display("T through the element %0d %0d", c.e[k].a[k], c.e[k].x[2]);
    c.m[k][3] = 5; $display("T two keys %0d num %0d", c.m[k][3], c.m[k].num());
    c.b[{k, "z"}] = 1;
    foreach (c.a[j]) c.b[j] = c.a[j] + 1;
    $display("T foreach %0d num %0d", c.b[k], c.b.num());
    found = c.b.first(i); $display("T first %0d %0d", found, i == k);
    found = c.b.next(i); $display("T next %0d %0d", found, i == {k, "z"});
    c.b.delete(k); $display("T delete %0d %0d", c.b.num(), c.b.exists(k));
    c.meth(k); $display("T method %0d static %0d", c.a[k], C::st[k]);
  endfunction
  initial begin
    c = new;
    forms("k"); timed("k");
    c = new;
    forms("a_name_over_eight"); timed("a_name_over_eight");
    $finish;
  end
endmodule
"#;
    let once = [
        "compound 8",
        "ref 48",
        "output 33",
        "string texts",
        "real 2.50",
        "part-select 51",
        "wide 000000090000000000000001",
        "handle 6",
        "through the element 8 9",
        "two keys 5 num 1",
        "foreach 34 num 2",
        "first 1 1",
        "next 1 1",
        "delete 1 0",
        "method 6 static 4",
        "fork 11 12 num 2",
    ];
    check("forms", src, &[once, once].concat());
}

/// §8.4, §7.4, §7.10: the handle itself comes from an array, a queue, an
/// associative array, a formal or another object.
#[test]
fn the_handle_can_come_from_any_collection() {
    let src = r#"
class C; int a [string]; endclass
class Holder; C c; C q [$]; function new; c = new; endfunction endclass
module top;
  Holder h; C arr [2]; C as [string];
  function automatic void put(C c, string k, int v); c.a[k] = v; endfunction
  function automatic void f(string k);
    arr[1] = new; arr[1].a[k] = 1;
    as[k] = new; as[k].a[k] = 2;
    h = new; h.c.a[k] = 3;
    h.q.push_back(arr[1]); h.q[0].a[k] += 10;
    put(h.c, {k, "_2"}, 4);
    $display("T %0d %0d %0d %0d", arr[1].a[k], as[k].a[k], h.c.a[k], h.c.a[{k, "_2"}]);
  endfunction
  initial begin f("k"); f("a_name_over_eight"); $finish; end
endmodule
"#;
    check("receivers", src, &["11 2 3 4", "11 2 3 4"]);
}

/// §7.8.4: an integral key over 64 bits is a key, not an index: values that
/// share their low 64 bits name different entries.
#[test]
fn a_wide_integral_key_keeps_its_own_entry() {
    let src = r#"
class C; int a [bit [99:0]]; int u [bit [63:0]]; endclass
module top;
  C c;
  function automatic void put(bit [99:0] k, int v); c.a[k] = v; c.a[k] += 10; endfunction
  function automatic void put64(bit [63:0] k, int v); c.u[k] = v; endfunction
  initial begin
    c = new;
    put(100'h0_0000_0000_0000_0000_0000_0007, 1);
    put(100'h1_0000_0000_0000_0000_0000_0007, 2);
    put(100'h8_0000_0000_ffff_ffff_ffff_ffff, 3);
    put64(7, 2); put64(64'hffff_ffff_ffff_ffff, 3);
    $display("T %0d %0d %0d num %0d", c.a[7], c.a[100'h1_0000_0000_0000_0000_0000_0007],
             c.a[100'h8_0000_0000_ffff_ffff_ffff_ffff], c.a.num());
    $display("T %0d %0d num %0d", c.u[7], c.u[64'hffff_ffff_ffff_ffff], c.u.num());
    $finish;
  end
endmodule
"#;
    check("wide_key", src, &["11 12 13 num 3", "2 3 num 2"]);
}

/// §7.8.2, §11.4.1, §11.4.2: a call in the key runs once per store.
#[test]
fn a_key_with_a_side_effect_is_evaluated_once() {
    let src = r#"
class C; int a [string]; int w [bit [99:0]]; endclass
module top;
  C c; int calls;
  function automatic string name(string stem); calls++; return stem; endfunction
  function automatic bit [99:0] wide(); calls++; return {68'(calls), 32'd5}; endfunction
  function automatic void f(string stem);
    calls = 0; c.a[name(stem)] = 1; $write("T %0d", calls);
    calls = 0; c.a[name(stem)] += 2; $write(" %0d", calls);
    calls = 0; c.a[name(stem)]++; $write(" %0d", calls);
    calls = 0; c.w[wide()] = 1; $display(" %0d, %0d entries, a = %0d", calls, c.a.num(), c.a[stem]);
  endfunction
  initial begin c = new; f("k"); f("a_name_over_eight"); $finish; end
endmodule
"#;
    check(
        "side_effect",
        src,
        &["1 1 1 1, 1 entries, a = 4", "1 1 1 1, 2 entries, a = 4"],
    );
}

/// §7.8.6: a store whose key has an x or z bit is ignored, with a warning. The
/// key gives no array index either, so it takes the way of a long key.
#[test]
fn an_unknown_key_makes_no_entry() {
    let src = r#"
class C;
  int i [int]; int l [logic [7:0]]; int w [logic [99:0]]; int b [bit [99:0]]; string s [int];
endclass
module top;
  C c;
  function automatic void put(logic [31:0] x, logic [99:0] wx);
    c.i[x] = 5; c.i[x] += 5; c.i[x]++; c.l[x[7:0]] = 5;
    c.w[wx] = 5; c.b[wx] = 5; c.s[x] = "text";
    $display("T %0d %0d %0d %0d %0d", c.i.num(), c.l.num(), c.w.num(), c.b.num(), c.s.num());
  endfunction
  initial begin
    c = new;
    put('x, 'x);
    put(32'h1z, {68'h1, 32'hx0});
    put(7, 7);
    $display("T %0d %0d", c.i[7], c.w[7]);
    $finish;
  end
endmodule
"#;
    check(
        "unknown_key",
        src,
        &["0 0 0 0 0", "0 0 0 0 0", "1 1 1 1 1", "11 5"],
    );
}

/// §7.4.5, §11.5.1: an array that has an index drops a store whose index does
/// not fit, though its low bits name an element, and one whose index has an x
/// or z bit.
#[test]
fn an_index_that_names_no_element_selects_nothing() {
    let src = r#"
typedef struct { int a [3]; } s_t;
class C; int f [4]; int d []; int q [$]; endclass
module top;
  C c; s_t s; int g [4];
  function automatic void wide(logic [99:0] k);
    c.f[k] = 9; c.d[k] = 9; c.q[k] = 9; s.a[k] = 9; g[k] = 9;
  endfunction
  function automatic void put(logic [31:0] k);
    c.f[k] = 9; c.d[k] = 9; c.q[k] = 9; s.a[k] = 9; g[k] = 9;
  endfunction
  function automatic void show();
    $display("T %p %p %p %p %p", c.f, c.d, c.q, s.a, g);
  endfunction
  initial begin
    c = new;
    c.d = new[4];
    c.q = '{0, 0, 0, 0};
    s.a = '{0, 0, 0};
    wide(100'h1_0000_0000_0000_0000_0000_0001); show();
    put('x); put(32'hz); put(32'h1x); show();
    put(1); show();
    $finish;
  end
endmodule
"#;
    let none = "'{0, 0, 0, 0} '{0, 0, 0, 0} '{0, 0, 0, 0} '{0, 0, 0} '{0, 0, 0, 0}";
    check(
        "no_element",
        src,
        &[
            none,
            none,
            "'{0, 9, 0, 0} '{0, 9, 0, 0} '{0, 9, 0, 0} '{0, 9, 0} '{0, 9, 0, 0}",
        ],
    );
}
