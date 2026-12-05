// A class property whose type is a typedef of string, or a class type parameter bound to string, is a string
// property: printed, joined, compared and selected as text (IEEE 1800-2023 6.16, 8.25, 11.4.12, 21.2.1.3).
// PASS/FAIL per check; each shape is compared with a plain `string` property of the same value.
`define CK(TAG, COND) if (COND) $display("PASS %s", TAG); else $display("FAIL %s", TAG);
typedef string name_t;
typedef name_t name2_t;
package pk; typedef string pname_t; endpackage
class Plain;
  string s = "abc";
  function bit lt();   return s < "b"; endfunction
  function string jn(); return {s, "x"}; endfunction
  function string fm(); return $sformatf("[%s]", s); endfunction
  function int chr(int i); return s[i]; endfunction
  function bit cmp(Plain o); return o.s < "b"; endfunction
endclass
class Td;
  name_t nm = "abc";
  name2_t nm2 = "abc";
  pk::pname_t pn = "abc";
  name_t q[$];
  static name_t sn = "abc";
  function bit lt();   return nm < "b"; endfunction
  function string jn(); return {nm, "x"}; endfunction
  function string fm(); return $sformatf("[%s]", nm); endfunction
  function int chr(int i); return nm[i]; endfunction
  function bit cmp(Td o); return o.nm < "b"; endfunction
endclass
class Local;
  typedef string lname_t;
  lname_t ln = "abc";
  function bit lt(); return ln < "b"; endfunction
endclass
class P #(type T = string);
  T v;
  function new(); v = "abc"; endfunction
  function bit lt();   return v < "b"; endfunction
  function string jn(); return {v, "x"}; endfunction
  function string fm(); return $sformatf("[%s]", v); endfunction
  function int chr(int i); return v[i]; endfunction
  function bit cmp(P#(T) o); return o.v < "b"; endfunction
endclass
class PI #(type T = int);
  T v;
  function bit lt(); return v < 98; endfunction
  function int bit0(); return v[0]; endfunction
endclass
typedef string sq_t[$];
typedef string sa_t[2];
typedef string aa_t[string];
class Coll;
  sq_t  names;
  sa_t  fixed;
  aa_t  assoc;
  name_t eq[$];
  name_t ea[2];
  function new();
    names.push_back("abc"); names.push_back("de");
    fixed[0] = "fg"; fixed[1] = "hij";
    assoc["k"] = "lmn";
    eq.push_back("xyz"); ea[0] = "pq"; ea[1] = "rst";
  endfunction
  function int count(); int n = 0; foreach (names[i]) n++; return n; endfunction
endclass
class Sub extends Td; endclass
class SubP extends P #(string); endclass
module top;
  Plain pl; Td t; Local lc; P #(string) ps; P #() pd; P #(name_t) pt; PI #(int) pii; PI #(string) pis;
  Sub sb; SubP sp; Coll co; int n;
  string txt;
  initial begin
    pl = new; t = new; lc = new; ps = new; pd = new; pt = new; pii = new; pis = new; sb = new; sp = new; co = new;
    t.q.push_back("abc");
    pii.v = 16706; pis.v = "AB";
    // the text of each property, printed with %s: no padding
    $sformat(txt, "[%s]", pl.s);      `CK("S_plain",        txt == "[abc]")
    $sformat(txt, "[%s]", t.nm);      `CK("S_typedef",      txt == "[abc]")
    $sformat(txt, "[%s]", t.nm2);     `CK("S_typedef_of_typedef", txt == "[abc]")
    $sformat(txt, "[%s]", t.pn);      `CK("S_pkg_typedef",  txt == "[abc]")
    $sformat(txt, "[%s]", lc.ln);     `CK("S_class_typedef", txt == "[abc]")
    $sformat(txt, "[%s]", ps.v);      `CK("S_param_string", txt == "[abc]")
    $sformat(txt, "[%s]", pd.v);      `CK("S_param_default", txt == "[abc]")
    $sformat(txt, "[%s]", pt.v);      `CK("S_param_typedef", txt == "[abc]")
    $sformat(txt, "[%s]", sb.nm);     `CK("S_inherited",    txt == "[abc]")
    $sformat(txt, "[%s]", sp.v);      `CK("S_inherited_param", txt == "[abc]")
    $sformat(txt, "[%s]", Td::sn);    `CK("S_static",       txt == "[abc]")
    $sformat(txt, "[%s]", t.q[0]);    `CK("S_queue_elem",   txt == "[abc]")
    // joined with a literal
    txt = {pl.s, "x"};  `CK("J_plain",   txt == "abcx")
    txt = {t.nm, "x"};  `CK("J_typedef", txt == "abcx")
    txt = {ps.v, "x"};  `CK("J_param",   txt == "abcx")
    // ordered by characters: "abc" < "b" although it has more bytes
    `CK("O_plain",        pl.s < "b")
    `CK("O_typedef",      t.nm < "b")
    `CK("O_typedef_rev",  "b" > t.nm)
    `CK("O_typedef_of_typedef", t.nm2 < "b")
    `CK("O_pkg_typedef",  t.pn < "b")
    `CK("O_class_typedef", lc.ln < "b")
    `CK("O_param_string", ps.v < "b")
    `CK("O_param_default", pd.v < "b")
    `CK("O_param_typedef", pt.v < "b")
    `CK("O_inherited",    sb.nm < "b")
    `CK("O_inherited_param", sp.v < "b")
    `CK("O_static",       Td::sn < "b")
    `CK("O_queue_elem",   t.q[0] < "b")
    // the same class bound to int is an integer: 16706 is not less than 98, "AB" is less than "b"
    `CK("O_param_int",    !(pii.v < "b"))
    `CK("O_param_int_lt", !pii.lt())
    `CK("O_param_string_other_class", pis.v < "b")
    `CK("B_param_int_bit", pii.bit0() == 0)
    // methods of the class, bare names: interpreted and compiled alike
    `CK("M_plain_lt",     pl.lt())
    `CK("M_plain_jn",     pl.jn() == "abcx")
    `CK("M_plain_fm",     pl.fm() == "[abc]")
    `CK("M_plain_chr",    pl.chr(1) == 98)
    `CK("M_plain_cmp",    pl.cmp(pl))
    `CK("M_typedef_lt",   t.lt())
    `CK("M_typedef_jn",   t.jn() == "abcx")
    `CK("M_typedef_fm",   t.fm() == "[abc]")
    `CK("M_typedef_chr",  t.chr(1) == 98)
    `CK("M_typedef_cmp",  t.cmp(t))
    `CK("M_class_typedef_lt", lc.lt())
    `CK("M_param_lt",     ps.lt())
    `CK("M_param_jn",     ps.jn() == "abcx")
    `CK("M_param_fm",     ps.fm() == "[abc]")
    `CK("M_param_chr",    ps.chr(1) == 98)
    `CK("M_param_cmp",    ps.cmp(ps))
    `CK("M_param_typedef_lt",  pt.lt())
    `CK("M_param_typedef_chr", pt.chr(2) == 99)
    `CK("M_inherited_param_chr", sp.chr(0) == 97)
    `CK("M_param_int_not_string", pii.lt() == 0)
    // length and methods of the string
    `CK("L_typedef", t.nm.len() == 3)
    `CK("L_param",   ps.v.len() == 3)
    `CK("U_typedef", t.nm.toupper() == "ABC")
    `CK("U_param",   ps.v.toupper() == "ABC")
    // collections of strings, through a typedef of the collection or of the element
    `CK("C_queue_size",     co.names.size() == 2)
    `CK("C_queue_elem_cmp", co.names[0] < "b")
    `CK("C_queue_elem_eq",  co.names[1] == "de")
    n = 0; foreach (co.names[i]) n++;           `CK("C_queue_foreach", n == 2)
    `CK("C_queue_method_foreach", co.count() == 2)
    `CK("C_fixed_elem_cmp", co.fixed[0] < "g")
    n = 0; foreach (co.fixed[i]) n++;           `CK("C_fixed_foreach", n == 2)
    `CK("C_assoc_elem_eq",  co.assoc["k"] == "lmn")
    `CK("C_assoc_elem_cmp", co.assoc["k"] < "m")
    `CK("C_elem_queue_cmp", co.eq[0] < "y")
    `CK("C_elem_fixed_cmp", co.ea[1] > "r")
    n = 0; foreach (co.eq[i]) n++;              `CK("C_elem_queue_foreach", n == 1)
    n = 0; foreach (co.ea[i]) n++;              `CK("C_elem_fixed_foreach", n == 2)
    $sformat(txt, "[%s]", co.names[0]);         `CK("C_queue_elem_s", txt == "[abc]")
    $sformat(txt, "[%s]", co.assoc["k"]);       `CK("C_assoc_elem_s", txt == "[lmn]")
    // %p prints a string quoted
    $sformat(txt, "%p", pl);  `CK("P_plain",   txt == "'{s:\"abc\"}")
    $sformat(txt, "%p", ps);  `CK("P_param",   txt == "'{v:\"abc\"}")
    $finish;
  end
endmodule
