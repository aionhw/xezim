//! IEEE 1800-2017 §7.4, §7.6, §10.4.2, §10.9.1, §25.9, §25.10: an array of
//! virtual interfaces of several dimensions, one that is a member of a
//! structure, and a nonblocking assignment to a virtual interface bind each
//! interface as `=` binds a variable. They stored a number, and every access
//! through the virtual interface read x or did nothing.

/// The lines starting with `T|` that `src` prints.
fn t_lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    (sim.output.iter())
        .filter_map(|o| o.message.strip_prefix("T|"))
        .map(|l| l.trim_end().to_string())
        .collect()
}

/// After `body`, `cond` holds. The case runs in the top module and in an
/// instance.
fn check(decl: &str, body: &str, cond: &str) {
    let items = format!(
        "bit clk; always #5 clk = !clk; ifc i(clk), j(clk); ifc g[2](clk); int k = 1; longint t;
  initial begin i.id = 1; j.id = 2; g[0].id = 3; g[1].id = 4; end
  {decl}
  initial begin #1; {body} #1 $display(\"T|%0d\", {cond}); $finish; end
  initial #60 $finish;"
    );
    for (top, sub) in [(items.as_str(), ""), ("sub s();", items.as_str())] {
        let src = format!(
            "`timescale 1ns/1ns
interface ifc(input bit clk); logic a = 0; int id = 0; function int f(); return id; endfunction endinterface
module sub; {sub} endmodule
module top; {top} endmodule
"
        );
        assert_eq!(t_lines(&src), ["1"], "{src}");
    }
}

#[test]
fn elements_of_an_array_of_several_dimensions() {
    let x = "virtual ifc x[2][2], y[2][2], r[2], v;";
    for (body, cond) in [
        ("x[1][0] = i;", "x[1][0].id == 1 && x[0][1] == null"),
        ("x[k][k-1] = i;", "x[1][0].f() == 1"),
        ("x[1][0] = i; x[1][0].a = 1;", "i.a == 1"),
        ("x[1][0] = i; v = x[1][0];", "v.id == 1"),
        ("x[1][0] = i; r = x[1];", "r[0].id == 1 && r[1] == null"),
        ("r[1] = i; x[1] = r;", "x[1][1].id == 1"),
        ("x[1][0] = i; y = x;", "y[1][0].id == 1"),
        ("x[1][0] = i; x[1][0] = null;", "x[1][0] == null"),
        ("x[1][0] = i; @(posedge x[1][0].clk) t = $time;", "t == 5"),
    ] {
        check(x, body, cond);
    }
    check(
        "virtual ifc x[2][2][2];",
        "x[1][0][1] = j;",
        "x[1][0][1].id == 2 && x[1][0][0] == null",
    );
}

#[test]
fn patterns_of_an_array_of_several_dimensions() {
    let x = "virtual ifc x[2][2], v;";
    let all = "x = '{'{i, j}, '{j, i}};";
    for (body, cond) in [
        (
            all.to_string(),
            "x[0][0].id == 1 && x[0][1].id == 2 && x[1][0].id == 2",
        ),
        (
            format!("{all} x = '{{x[1], x[0]}};"),
            "x[0][0].id == 2 && x[1][0].id == 1",
        ),
        (
            format!("{all} x[0] = '{{x[0][1], x[0][0]}};"),
            "x[0][0].id == 2 && x[0][1].id == 1",
        ),
        (
            format!("{all} x = '{{default: null}};"),
            "x[1][0] == null && x[0][1] == null",
        ),
        (
            "v = i; x = '{default: v};".into(),
            "x[1][0].id == 1 && x[0][1].id == 1",
        ),
        (
            "x[1] = '{i, null};".into(),
            "x[1][0].id == 1 && x[1][1] == null",
        ),
        ("x[1] = g;".into(), "x[1][0].id == 3 && x[1][1].id == 4"),
    ] {
        check(x, &body, cond);
    }
    check(
        "virtual ifc x[2][2] = '{'{i, j}, '{j, i}};",
        "",
        "x[1][0].id == 2 && x[1][1].id == 1",
    );
    check(
        "virtual ifc x[1:0][0:1];",
        "x = '{'{i, j}, '{j, i}};",
        "x[1][0].id == 1 && x[0][0].id == 2",
    );
    let c = "class C; virtual ifc x[2][2]; endclass C c = new;";
    check(
        c,
        "c.x = '{'{i, j}, '{j, i}};",
        "c.x[1][0].id == 2 && c.x[1][1].id == 1",
    );
    check(
        c,
        "c.x[1] = '{i, j};",
        "c.x[1][0].id == 1 && c.x[1][1].id == 2",
    );
}

#[test]
fn an_array_in_a_structure() {
    let s = "struct {virtual ifc x[2]; int n;} s, t; virtual ifc r[2];";
    for (body, cond) in [
        ("s.x[1] = i;", "s.x[1].id == 1 && s.x[0] == null"),
        ("s.x[k] = i; s.x[k].a = 1;", "i.a == 1 && s.x[k].a == 1"),
        ("s.x[1] = i; t = s;", "t.x[1].id == 1"),
        ("s.x = '{i, j};", "s.x[1].id == 2"),
        ("s = '{'{i, j}, 3};", "s.x[1].id == 2 && s.n == 3"),
        ("r[1] = j; s.x = r;", "s.x[1].id == 2"),
        ("s.x[1] <= i;", "s.x[1].id == 1"),
        ("s.x[1] = i; @(posedge s.x[1].clk) t.n = $time;", "t.n == 5"),
        ("s.x[1] = i; wait (s.x[1].clk) t.n = $time;", "t.n == 5"),
    ] {
        check(s, body, cond);
    }
    let a = "typedef struct {virtual ifc x[2]; virtual ifc v;} st; st s[2]; struct {st n;} u;";
    for (body, cond) in [
        ("s[1].v = i;", "s[1].v.id == 1 && s[0].v == null"),
        ("s[k].x[0] = i;", "s[1].x[0].id == 1 && s[k].x[1] == null"),
        ("s[1].v = i; @(posedge s[1].v.clk) t = $time;", "t == 5"),
        ("u.n.x[1] = i;", "u.n.x[1].id == 1"),
    ] {
        check(a, body, cond);
    }
}

#[test]
fn nonblocking_assignments() {
    let d = "virtual ifc x, y, z[2], w[2], m[2][2], n[2][2]; int r;
  class C; virtual ifc x; virtual ifc z[2]; virtual ifc m[2][2]; \
  static virtual ifc s; task put(virtual ifc v); x <= v; endtask endclass C c = new;
  function automatic virtual ifc pick(int n); if (n == 1) return i; return j; endfunction";
    for (body, cond) in [
        ("x <= i;", "x.id == 1"),
        ("x <= i; x <= j;", "x.id == 2"),
        ("x = i; x <= null;", "x == null"),
        // The new interface takes effect after the active region, and is the
        // one that the right-hand side names when the statement runs.
        ("x = j; x <= i; r = x.id;", "r == 2 && x.id == 1"),
        ("y = i; x <= y; y = j;", "x.id == 1"),
        ("x = i; y = j; x <= y; y <= x;", "x.id == 2 && y.id == 1"),
        ("x = j; x <= #2 i; #1 r = x.id; #2;", "r == 2 && x.id == 1"),
        (
            "x = j; x <= @(posedge clk) i; #3 r = x.id; #2;",
            "r == 2 && x.id == 1",
        ),
        ("x <= pick(1);", "x.id == 1"),
        ("y = i; x <= k == 1 ? y : null;", "x.id == 1"),
        ("z[k] <= i; k = 0;", "z[1].id == 1"),
        ("z <= '{i, j};", "z[0].id == 1 && z[1].id == 2"),
        ("w[1] = i; z <= w; w[1] = j;", "z[1].id == 1"),
        ("m[1][0] <= i;", "m[1][0].id == 1"),
        ("m <= '{'{i, j}, '{j, i}};", "m[1][0].id == 2"),
        ("n[1][0] = i; m <= n; n[1][0] = j;", "m[1][0].id == 1"),
        ("c.x <= i;", "c.x.id == 1"),
        ("c.put(i);", "c.x.id == 1"),
        ("c.z[1] <= i;", "c.z[1].id == 1"),
        ("c.m[1][0] <= i;", "c.m[1][0].id == 1"),
        ("C::s <= i;", "C::s.id == 1"),
    ] {
        check(d, body, cond);
    }
}
