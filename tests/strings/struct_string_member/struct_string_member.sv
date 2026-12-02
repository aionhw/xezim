// A `string` member of an unpacked struct keeps its whole text, whichever way it is
// stored (IEEE 1800-2023 sections 6.16 and 7.2).
//
// A string has no declared length (6.16) and an unpacked struct may hold any type
// (7.2), so `v.name = s` must store every character of `s`. Each check below stores
// a 131-character text through ONE store path and reads it back; one PASS or FAIL
// line per check. A FAIL line says how many characters came back.
//
//   xezim --no-cache --simulate -s top struct_string_member.sv
//
// Non-blocking writes are in struct_string_member_nba.sv (one reference simulator
// rejects a non-blocking assignment to a string); a mailbox, queue methods, assignment
// patterns and a typedef of string are in struct_string_member_collections.sv.
//
// Groups (the name of a check starts with its group):
//   ctl_   controls: a plain string, a struct variable, a nested struct variable
//   elem_  the member of an element of a fixed, two-dimensional, dynamic, queue and
//          associative array, and of an element of a string-array member
//   cls_   the member of a struct property of a class, written inside and outside it
//   loc_   a struct local to a subroutine, an `output`/`ref` formal, an array local
//   copy_  a struct copied whole, element by element and by an assignment pattern
//   hier_  a struct variable and an array element of another module instance
//   val_   a struct that travels by value: a result, an actual, a read of a property
module child;
  typedef struct { string name; int id; int size; } rec_t;
  rec_t v;
  rec_t da[];
endmodule

module top;
  typedef struct { string name; int id; int size; } rec_t;
  typedef struct { string tag; rec_t inner; } nest_t;
  typedef struct { string names[2]; int n; } multi_t;

  string s;                 // the text every check stores: 131 characters
  int total = 0, fails = 0;

  function automatic void check_text(string what, string got, string want);
    total++;
    if (got == want) $display("PASS %s", what);
    else begin
      fails++;
      $display("FAIL %s: %0d characters read back, %0d expected", what, got.len(), want.len());
    end
  endfunction
  function automatic void check(string what, string got);
    check_text(what, got, s);
  endfunction
  function automatic void check_bool(string what, bit ok);
    total++;
    if (ok) $display("PASS %s", what);
    else begin
      fails++;
      $display("FAIL %s", what);
    end
  endfunction

  // ---- classes ----
  class holder_c;
    rec_t one;
    rec_t fixed[2];
    rec_t dyn[];
    rec_t que[$];
    nest_t nest;
    function void set_one(string p);   one.name = p; endfunction
    function void set_fixed(string p); fixed[1].name = p; endfunction
    function void set_dyn(string p);   dyn = new[2]; dyn[1].name = p; endfunction
    function void set_que(string p);   rec_t t; t.name = p; que.push_back(t); endfunction
    function void set_nest(string p);  nest.inner.name = p; nest.tag = p; endfunction
    function string name_of();         return one.name; endfunction
    function rec_t get_one();          return one; endfunction
    function rec_t make(string p);     rec_t r; r.name = p; return r; endfunction
    function void put(rec_t a);        one = a; endfunction
  endclass

  // the shape of a list of path slices: a dynamic array of structs that grows by one
  class concat_c;
    rec_t slices[];
    function void add(string p);
      rec_t t;
      t.name = p;
      slices = new[slices.size() + 1](slices);
      slices[slices.size() - 1] = t;
    endfunction
  endclass

  // ---- subroutines ----
  function automatic string local_member(string p);
    rec_t t; t.name = p; return t.name;
  endfunction
  function automatic string local_array(string p);
    rec_t la[2]; la[1].name = p; return la[1].name;
  endfunction
  function automatic void   out_formal(output rec_t a, input string p); a.name = p; endfunction
  task automatic           out_task(output rec_t a, input string p);    a.name = p; endtask
  function automatic void   ref_formal(ref rec_t a, input string p);    a.name = p; endfunction
  function automatic rec_t  make(string p); rec_t r; r.name = p; r.id = 3; return r; endfunction
  function automatic string take(rec_t a);  return a.name; endfunction
  function automatic string take_ref(ref rec_t a); return a.name; endfunction
  function automatic rec_t  pass(rec_t a);  return make(a.name); endfunction

  child c1();
  rec_t v, v2, fa[2], da[], q[$], aa[string];
  rec_t two[2][2];
  nest_t o, o2;
  multi_t mv;
  holder_c h;
  concat_c c;
  string plain, res;

  // Declared here rather than in the initial block below (as in the issue's
  // copy of this design): a struct declared inside a procedural block is a
  // separate, still-open case of the same cut (see the issue's follow-up).
  rec_t t;

  initial begin
    string s128;
    s = {"head.", {31{"abcd"}}, "xy"};
    s128 = s.substr(3, 130);          // 128 characters: fits the member cell exactly

    // ---- controls ----
    plain = s;                      check("ctl_plain_string", plain);
    v.name = s;                     check("ctl_struct_variable", v.name);
    o.inner.name = s; o.tag = s;    check("ctl_nested_inner", o.inner.name);
                                    check("ctl_nested_tag", o.tag);
    q.push_back(t);
    q[0].name = s128;
    check_text("ctl_128_characters_fit", q[0].name, s128);
    q.delete();

    // ---- elements of arrays ----
    fa[1].name = s;                 check("elem_fixed_array", fa[1].name);
    da = new[2]; da[1].name = s;    check("elem_dynamic_array", da[1].name);
    q.push_back(t); q[0].name = s;  check("elem_queue", q[0].name);
    aa["k"].name = s;               check("elem_associative_array", aa["k"].name);
    mv.names[1] = s;                check("elem_string_array_member", mv.names[1]);
    two[1][1].name = s;             check("elem_2d_fixed_array", two[1][1].name);
    da = new[1]; da[0].name = s;    da = new[3](da);
                                    check("elem_dynamic_array_grown", da[0].name);

    // ---- struct properties of a class ----
    h = new;
    h.set_one(s);                   check("cls_property_in_method", h.one.name);
                                    check("cls_property_read_by_method", h.name_of());
    h.one.name = ""; h.one.name = s; check("cls_property_outside", h.one.name);
    h.set_fixed(s);                 check("cls_fixed_array_in_method", h.fixed[1].name);
    h.fixed[0].name = s;            check("cls_fixed_array_outside", h.fixed[0].name);
    h.set_dyn(s);                   check("cls_dynamic_array_in_method", h.dyn[1].name);
    h.dyn[0].name = s;              check("cls_dynamic_array_outside", h.dyn[0].name);
    h.set_que(s);                   check("cls_queue_in_method", h.que[0].name);
    h.que[0].name = ""; h.que[0].name = s; check("cls_queue_outside", h.que[0].name);
    h.set_nest(s);                  check("cls_nested_inner", h.nest.inner.name);
                                    check("cls_nested_tag", h.nest.tag);
    c = new; c.add(s); c.add(s);    check("cls_grown_dynamic_array", c.slices[0].name);
                                    check("cls_grown_dynamic_array_2nd", c.slices[1].name);

    // ---- locals and formals ----
    check("loc_local_struct", local_member(s));
    check("loc_local_array_element", local_array(s));
    out_formal(v2, s);              check("loc_output_formal_function", v2.name);
    out_task(v2, s);                check("loc_output_formal_task", v2.name);
    ref_formal(v2, s);              check("loc_ref_formal", v2.name);

    // ---- a struct copied ----
    v.name = s; v2 = v;             check("copy_whole_struct", v2.name);
    v2.name = ""; v2.name = v.name; check("copy_member_by_member", v2.name);
    o2 = o;                         check("copy_nested_struct", o2.inner.name);
    fa[1].name = s; fa[0] = fa[1];  check("copy_fixed_element_to_element", fa[0].name);
    v2 = v;
    check_bool("copy_compare_equal", v2 == v);
    v2.name = {s, "x"};
    check_bool("copy_compare_not_equal", v2 != v);
    v = '{s, 1, 2};                 check("copy_assignment_pattern", v.name);
    t.name = s; t.id = 5;
    q.delete(); q.push_back(v);     check("copy_push_back", q[0].name);
    fa[0] = t;                      check("copy_into_fixed_element", fa[0].name);
    da = new[2]; da[1] = t;         check("copy_into_dynamic_element", da[1].name);
    v2 = q.pop_front();             check("copy_pop_front", v2.name);
    v.name = ""; v.name = {v.name, s}; check("copy_concat_with_itself", v.name);

    // ---- another module instance ----
    c1.v.name = s;                  check("hier_instance_variable", c1.v.name);
    c1.da = new[2]; c1.da[1].name = s; check("hier_instance_dynamic_array", c1.da[1].name);

    // ---- a struct that travels by value ----
    check("val_function_result_member", make(s).name);
    v2 = make(s);                   check("val_function_result_assigned", v2.name);
    res = take(make(s));            check("val_result_as_actual", res);
    v.name = s;
    res = take(v);                  check("val_by_value_actual", res);
    res = take_ref(v);              check("val_ref_actual", res);
    check("val_result_of_result", pass(make(s)).name);
    q.delete(); q.push_front(make(s)); check("val_result_pushed", q[0].name);
    v2 = h.make(s);                 check("val_method_result_assigned", v2.name);
    check("val_method_result_member", h.make(s).name);
    h.one.name = s;
    v2 = h.get_one();               check("val_method_returns_property", v2.name);
    v2 = h.one;                     check("val_read_of_property", v2.name);
    h.put(t);                       check("val_by_value_actual_to_method", h.one.name);
    h.one = make(s);                check("val_result_into_property", h.one.name);

    $display("SUMMARY %0d of %0d checks failed", fails, total);
    $finish;
  end
endmodule
