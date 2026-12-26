//! §6.16, §8.4, §11.4.11: a handle and a string have no width, so a compiled
//! method takes the arms of a conditional and the operands of an equality
//! whole. An element whose type no width table holds counted as one bit.

use super::spec_width_paths::check_cli_paths;

const COMPILED: &[(&str, &str)] = &[("XEZIM_COMPILE_METHODS", "1"), ("XEZIM_METHOD_TIER", "0")];
const INTERPRETED: &[(&str, &str)] = &[("XEZIM_COMPILE_METHODS", "0")];

fn check(source: &str, expected: &[&str]) {
    check_cli_paths(source, COMPILED, expected);
    check_cli_paths(source, INTERPRETED, expected);
}

/// The shape of `uvm_default_factory::find_override_by_type`: an override
/// found in a queue or a table replaces the requested type.
#[test]
fn a_class_handle_from_either_arm_keeps_its_object() {
    check(
        r#"
module top;
  class item;
    int id;
    function new(int id); this.id = id; endfunction
  endclass
  function automatic int rd(item b); return b == null ? -1 : b.id; endfunction
  class tab;
    item m [int], s [string], q [$], held;
    static item last;
    tab o;
    function item get(bit k); return q[k]; endfunction
    function int asg(int k); item b; b = m.exists(k) ? m[k] : null; return rd(b); endfunction
    function int els(int k); item b; b = !m.exists(k) ? null : m[k]; return rd(b); endfunction
    function int two(int k); item b; b = m.exists(k) ? m[k] : m[0]; return rd(b); endfunction
    function int nest(int k); item b; b = k < 4 ? (k < 2 ? o.m[k] : o.m[k]) : null; return rd(b); endfunction
    function int key(string k); item b; b = s.exists(k) ? s[k] : null; return rd(b); endfunction
    function int init(int k); item b = k < 4 ? m[k] : null; return rd(b); endfunction
    function int arg(int k); return rd(k < 4 ? m[k] : null); endfunction
    function int prop(int k); held = k < 4 ? m[k] : null; last = held; return rd(last); endfunction
    function int push(int k); item l [$]; l.push_back(k < 4 ? m[k] : null); return rd(l[0]); endfunction
    function item pick(int k); return k < 4 ? m[k] : null; endfunction
    function int call(bit k); item b; b = k ? get(k) : get(!k); return rd(b); endfunction
    function int same(int k); for (int i = 0; i < 4; i++) if ((k < 4 ? m[k] : null) == q[i]) return 10 + i; return -1; endfunction
  endclass
  tab t;
  initial begin
    t = new; t.o = t;
    for (int i = 0; i < 4; i++) begin
      automatic item n = new(10 + i);
      t.m[i] = n; t.q.push_back(n); t.s[$sformatf("k%0d", i)] = n;
    end
    for (int k = 2; k < 5; k++)
      $display("T|%0d %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d", t.asg(k), t.els(k), t.two(k), t.nest(k),
               t.key($sformatf("k%0d", k)), t.init(k), t.arg(k), t.prop(k), t.push(k), rd(t.pick(k)), t.same(k));
    $display("T|call %0d %0d", t.call(0), t.call(1));
  end
endmodule
"#,
        &[
            "T|12 12 12 12 12 12 12 12 12 12 12",
            "T|13 13 13 13 13 13 13 13 13 13 13",
            "T|-1 -1 10 -1 -1 -1 -1 -1 -1 -1 -1",
            "T|call 11 11",
        ],
    );
}

#[test]
fn a_string_element_in_an_arm_keeps_its_text() {
    check(
        r#"
module top;
  class tab;
    string m [int], q [$];
    tab o;
    function string asg(int k); string b; b = m.exists(k) ? m[k] : "none"; return b; endfunction
    function string two(int k); return k < 2 ? q[k] : o.m[0]; endfunction
    function string cat(int k); return {"<", k < 2 ? m[k] : "", ">"}; endfunction
    function bit eq(int k); return this.q[k] == "second" && o.m[k] != "first"; endfunction
  endclass
  tab t;
  initial begin
    t = new; t.o = t;
    t.m[0] = "first"; t.m[1] = "second"; t.q.push_back("first"); t.q.push_back("second");
    for (int k = 0; k < 3; k++) $display("T|%s %s %s", t.asg(k), t.two(k), t.cat(k));
    $display("T|eq %b %b", t.eq(0), t.eq(1));
  end
endmodule
"#,
        &["T|first first <first>", "T|second second <second>", "T|none first <>", "T|eq 0 1"],
    );
}

/// The elements of these types have no class and no width.
#[test]
fn an_interface_element_in_an_arm_keeps_its_instance() {
    check(
        r#"
interface ifc; int id; endinterface
module top;
  ifc u [4] ();
  virtual ifc v [4];
  for (genvar i = 0; i < 4; i++) initial begin u[i].id = 10 + i; v[i] = u[i]; end
  function automatic int rd(virtual ifc b); return b == null ? -1 : b.id; endfunction
  class tab;
    virtual ifc m [int]; tab o;
    static function int srd(virtual ifc b); return rd(b); endfunction
    function int rdm(virtual ifc b); return rd(b); endfunction
    function int meth(int k); return rdm(k < 4 ? o.m[k] : null); endfunction
    function int stat(int k); return srd(k < 4 ? o.m[k] : o.m[0]); endfunction
    function int push(int k); virtual ifc l [$]; l.push_back(k < 4 ? o.m[k] : null); return rd(l[0]); endfunction
    function int nest(int k); return rd(k < 4 ? (k < 2 ? o.m[0] : o.m[k]) : null); endfunction
    function int isnull(int k); return (k < 4 ? o.m[k] : null) == null ? -1 : 10 + k; endfunction
    function int eq(int k); return k < 4 && o.m[k] == o.m[1] ? k : -1; endfunction
  endclass
  tab t;
  initial begin
    #1 t = new; t.o = new;
    for (int i = 0; i < 4; i++) t.o.m[i] = v[i];
    for (int k = 1; k < 5; k++) $display("T|%0d %0d %0d %0d %0d %0d",
               t.meth(k), t.stat(k), t.push(k), t.nest(k), t.isnull(k), t.eq(k));
  end
endmodule
"#,
        &["T|11 11 11 10 11 1", "T|12 12 12 12 12 -1", "T|13 13 13 13 13 -1", "T|-1 10 -1 -1 -1 -1"],
    );
}

/// §6.20.3, §11.6.1: nor does the class that reads it know the element width
/// of a queue of a type parameter.
#[test]
fn an_element_of_a_type_parameter_is_not_cut_to_a_bit() {
    check(
        r#"
module top;
  class pool #(type T = int);
    T q [$], m [string];
  endclass
  class tab;
    pool #(int) p;
    pool #(longint) w;
    function bit eq(int i, int j); return p.q[i] == p.q[j]; endfunction
    function bit lt(int i, int j); return p.q[i] < p.q[j]; endfunction
    function bit eq8(int i); return p.q[i] == 8'h34; endfunction
    function bit mix(bit c, int i, int j); return (c ? w.q[i] : w.q[j]) === w.q[j]; endfunction
    function bit [35:0] cat(bit c); return {c ? p.q[0] : p.q[1], 4'h5}; endfunction
    function bit key(string a, string b); return p.m[a] != p.m[b]; endfunction
  endclass
  tab t;
  initial begin
    t = new; t.p = new; t.w = new;
    t.p.q.push_back(32'h1234); t.p.q.push_back(32'h2234); t.p.q.push_back(32'h34);
    t.w.q.push_back(64'h1_0000_0000); t.w.q.push_back(64'h2_0000_0000);
    t.p.m["a"] = 2; t.p.m["b"] = 4;
    $display("T|%b %b %b %b", t.eq(0, 1), t.eq(1, 1), t.lt(0, 1), t.lt(1, 0));
    $display("T|eq8 %b %b", t.eq8(0), t.eq8(2));
    $display("T|mix %b %b", t.mix(1, 0, 1), t.mix(0, 0, 1));
    $display("T|cat %h %h", t.cat(1), t.cat(0));
    $display("T|key %b %b", t.key("a", "b"), t.key("a", "a"));
  end
endmodule
"#,
        &["T|0 1 1 0", "T|eq8 0 1", "T|mix 0 1", "T|cat 000012345 000022345", "T|key 1 0"],
    );
}
