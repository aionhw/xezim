//! §7.4.6, §7.10.1: a write to a member of an unpacked-struct element that
//! its array does not have is ignored. The write used to create the missing
//! element's cell, so a later read of the same index returned the value.
use xezim::simulate;

const TYPES: &str = "
  typedef struct { int x; } inner_t;
  typedef struct { int f; string g; int a[2]; inner_t n; } s_t;
";

fn messages(body: &str) -> Vec<String> {
    let src = format!("module t;{TYPES}{body}\nendmodule");
    let sim = simulate(&src, 1_000).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

/// A fixed-size array of structs that is a class property, from outside the
/// class and from a method, with a zero-based and a `[2:4]` range.
#[test]
fn class_property_struct_element_out_of_range() {
    let msgs = messages(
        "
  class C;
    s_t sa[3];
    s_t b[2:4];
    function void w(int k); sa[k].f = 7; this.sa[k].g = \"z\"; endfunction
  endclass
  C c; s_t v; int k;
  initial begin
    c = new; k = 3; v.f = 5; v.g = \"w\"; v.a[1] = 6; v.n.x = 8;
    c.sa[k].f = 7; c.sa[k].g = \"bad\"; c.sa[k].a[1] = 7; c.sa[k].n.x = 7;
    $display(\"member %0d [%s] %0d %0d\", c.sa[k].f, c.sa[k].g, c.sa[k].a[1], c.sa[k].n.x);
    c.sa[4] = v; $display(\"whole %0d [%s]\", c.sa[4].f, c.sa[4].g);
    c.w(5); $display(\"method %0d [%s]\", c.sa[5].f, c.sa[5].g);
    c.b[1].f = 7; c.b[5].f = 7; c.b[4].f = 3;
    $display(\"range %0d %0d %0d\", c.b[1].f, c.b[5].f, c.b[4].f);
    c.sa[2] = v; c.w(1);
    $display(\"valid %0d [%s] %0d %0d %0d [%s]\", c.sa[2].f, c.sa[2].g,
             c.sa[2].a[1], c.sa[2].n.x, c.sa[1].f, c.sa[1].g);
  end",
    );
    assert_eq!(
        msgs,
        [
            "member 0 [] 0 0",
            "whole 0 []",
            "method 0 []",
            "range 0 0 3",
            "valid 5 [w] 6 8 7 [z]",
        ]
    );
}

/// The same for an array of structs that is a module variable.
#[test]
fn module_struct_element_out_of_range() {
    let msgs = messages(
        "
  s_t ms[3]; s_t mr[2:4]; s_t v; int k;
  initial begin
    k = 3; v.f = 5; v.g = \"w\"; v.a[1] = 6;
    ms[k].f = 7; ms[k].g = \"bad\"; ms[k].a[1] = 7; ms[k].n.x = 7;
    $display(\"member %0d [%s] %0d %0d\", ms[k].f, ms[k].g, ms[k].a[1], ms[k].n.x);
    ms[4] = v; $display(\"whole %0d [%s]\", ms[4].f, ms[4].g);
    mr[1].f = 7; mr[5].f = 7; mr[4].f = 3;
    $display(\"range %0d %0d %0d\", mr[1].f, mr[5].f, mr[4].f);
    ms[5].f <= 7; #1 $display(\"nba %0d\", ms[5].f);
    ms[2] = v; $display(\"valid %0d [%s] %0d\", ms[2].f, ms[2].g, ms[2].a[1]);
  end",
    );
    assert_eq!(
        msgs,
        [
            "member 0 [] 0 0",
            "whole 0 []",
            "range 0 0 3",
            "nba 0",
            "valid 5 [w] 6",
        ]
    );
}

/// A member write does not add an element to a queue or dynamic array; an
/// associative array still allocates one (§7.8.7).
#[test]
fn queue_and_dynamic_struct_element_out_of_range() {
    let msgs = messages(
        "
  typedef struct { int f; string g; } p_t;
  class C; s_t q[$]; s_t d[]; s_t aa[int]; p_t i[$] = '{ '{f: 1, g: \"a\"}, '{f: 2, g: \"b\"} }; endclass
  C c; s_t v;
  initial begin
    c = new; v.f = 5;
    c.q.push_back(v); c.q[0].f = 6; c.q[1].f = 9; c.q[4].f = 9;
    $display(\"queue %0d %0d %0d\", c.q.size(), c.q[0].f, c.q[4].f);
    c.d = new[2]; c.d[1].f = 4; c.d[2].f = 9;
    $display(\"dynamic %0d %0d %0d\", c.d.size(), c.d[1].f, c.d[2].f);
    c.aa[7].f = 4; $display(\"assoc %0d %0d\", c.aa.num(), c.aa[7].f);
    c.i[2].f = 9;
    $display(\"initialized %0d %0d [%s] %0d [%s] %0d\", c.i.size(), c.i[0].f, c.i[0].g,
             c.i[1].f, c.i[1].g, c.i[2].f);
  end",
    );
    assert_eq!(
        msgs,
        ["queue 1 6 0", "dynamic 2 4 0", "assoc 1 4", "initialized 2 1 [a] 2 [b] 0"]
    );
}

/// §7.4.6, §7.10.1: module-level collection cells can remain allocated
/// after delete. They must behave like absent elements.
#[test]
fn deleted_module_struct_elements_do_not_keep_member_values() {
    let msgs = messages(r#"
  typedef struct { int f; } rec_t;
  rec_t q[$], d[], tmp;
  int i = 0;
  initial begin
    tmp.f = 3;
    q.push_back(tmp); d = new[1]; d[0] = tmp;
    $display("%0d %0d", q[i].f, d[i].f);
    q.delete(); d.delete();
    $display("%0d %0d", q[i].f, d[i].f);
    q[i].f = 7; d[i].f = 8;
    $display("%0d %0d %0d %0d", q[i].f, d[i].f, q.size(), d.size());
  end"#);
    assert_eq!(msgs, ["3 3", "0 0", "0 0 0 0"]);
}
