// A `string` member of an unpacked struct keeps its whole text through a mailbox, the
// queue methods that copy elements, assignment patterns, a `typedef` of `string` as the
// member type, and a dynamic array of strings as a member (IEEE 1800-2023 sections
// 6.16 and 7.2), as struct_string_member.sv does for the store paths. One PASS or FAIL
// line per check.
//
//   xezim --no-cache --simulate -s top struct_string_member_collections.sv
module top;
  typedef struct { string name; int id; } rec_t;
  typedef struct { string labels[]; int n; } dyn_t;
  typedef string str_t;
  typedef struct { str_t label; int id; } alias_t;

  string s;
  int total = 0, fails = 0;

  function automatic void check(string what, string got);
    total++;
    if (got == s) $display("PASS %s", what);
    else begin
      fails++;
      $display("FAIL %s: %0d characters read back, %0d expected", what, got.len(), s.len());
    end
  endfunction

  mailbox #(rec_t) mb = new;
  rec_t v, v2, q[$], q2[$], aa[string], arr3[3];
  alias_t al, al2, alq[$];
  dyn_t dm;

  initial begin
    s = {"head.", {31{"abcd"}}, "xy"};
    v.name = s; v.id = 7;
    mb.put(v); mb.get(v2);          check("coll_mailbox", v2.name);
    q.push_back(v); q.push_back(v);
    q2 = q.find(x) with (x.id == 7); check("coll_find_with", q2[0].name);
    q2 = q.find_first(x) with (x.id == 7);
    v2 = q2[0];                     check("coll_find_first", v2.name);
    q.insert(0, v);                 check("coll_insert", q[0].name);
    aa["k"] = v; v2.name = "";
    v2 = aa["k"];                   check("coll_associative_array_read", v2.name);
    arr3 = '{v, v, v};              check("coll_array_pattern", arr3[1].name);
    q2 = '{v, v};                   check("coll_queue_pattern", q2[1].name);
    al.label = s;                   check("coll_alias_variable", al.label);
    alq.push_back(al); alq[0].label = s; check("coll_alias_queue", alq[0].label);
    al2 = al;                       check("coll_alias_copy", al2.label);
    dm.labels = new[2]; dm.labels[1] = s; check("coll_dynamic_string_member", dm.labels[1]);
    $display("SUMMARY %0d of %0d checks failed", fails, total);
    $finish;
  end
endmodule
