//! §8.25 with §12.7.3: a `foreach` array named through a parameterized
//! class scope — `foreach (p::lib#(W)::seqs[i])` inside the class, the
//! same spelling with a literal specialization outside it, and the
//! bare package-qualified scope `p::lib::seqs` (§8.25.1 defaults).
//! The header used to be parse-rejected at the `#`, and the bare
//! spelling iterated a phantom element of an empty queue. Each
//! specialization's static queue is its own (§8.25): elements pushed
//! through one spelling are the ones `foreach` visits through another
//! spelling of the same specialization, and no other.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100).expect("simulate");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn foreach_visits_the_named_specializations_queue() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let o = lines(
        r#"
package p;
  class lib #(int W = 8);
    static int seqs[$];
    function int count();
      int n;
      foreach (p::lib#(W)::seqs[i]) n++;
      return n;
    endfunction
    function int sum();
      int s;
      foreach (lib#(W)::seqs[i]) s += p::lib#(W)::seqs[i];
      return s;
    endfunction
  endclass
endpackage
module top;
  initial begin
    p::lib#(8) a = new();
    p::lib#(16) b = new();
    int n;
    // Empty queues iterate zero times, through every spelling.
    $display("T|empty %0d %0d", a.count(), b.count());
    foreach (p::lib::seqs[i]) n++;
    $display("T|empty-bare %0d", n);
    p::lib#(8)::seqs.push_back(10);
    p::lib#(8)::seqs.push_back(20);
    p::lib#(16)::seqs.push_back(99);
    $display("T|sizes %0d %0d %0d", p::lib#(8)::seqs.size(),
             p::lib#(16)::seqs.size(), p::lib::seqs.size());
    $display("T|counts %0d %0d", a.count(), b.count());
    $display("T|sums %0d %0d", a.sum(), b.sum());
    n = 0;
    foreach (p::lib#(8)::seqs[i]) n += p::lib#(8)::seqs[i];
    $display("T|outside %0d", n);
    n = 0;
    foreach (p::lib::seqs[i]) n += p::lib::seqs[i];
    $display("T|bare %0d", n);
  end
endmodule
"#,
    );
    for want in [
        "T|empty 0 0",
        "T|empty-bare 0",
        "T|sizes 2 1 2",
        "T|counts 2 1",
        "T|sums 30 99",
        "T|outside 30",
        "T|bare 30",
    ] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
}

/// §8.25.1/§26.3: every access spelling of a package-qualified class
/// scope names the same static store — indexed and whole-collection
/// writes, fixed arrays (one- and multi-dimensional), struct fields,
/// compound assignment — and a package variable named like another
/// package's class keeps its own storage. Inside the class the bare
/// package-qualified scope is the current specialization (§8.25.1);
/// `#()` is the default. An x/z index reads the Table 7-1 default
/// (§7.4.6), never element 0.
#[test]
fn package_qualified_class_scope_accesses_share_one_store() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let o = lines(
        r#"
package p;
  class lib #(int W = 8);
    static int seqs[$];
    static int map[string];
    static int arr[4:7];
    static int grid[2][3];
    typedef struct { int f; } pt_t;
    static pt_t pts[$];
    static int dyn[];
    function int inside_sizes();
      // Current specialization (this object), then the default.
      return p::lib::seqs.size() * 10 + p::lib#()::seqs.size();
    endfunction
  endclass
endpackage
module top;
  initial begin
    logic [3:0] xi;
    int n;
    p::lib#(8) a = new();
    p::lib#(16) b = new();
    // Indexed writes through the bare spelling, read back both ways.
    p::lib::seqs.push_back(10);
    p::lib::seqs[0] = 11;
    p::lib#(8)::seqs.push_back(20);
    p::lib::seqs[1] += 1;
    p::lib::seqs[0]++;
    $display("T|writes %0d %0d", p::lib#(8)::seqs[0], p::lib::seqs[1]);
    p::lib::map["k"] = 5;
    $display("T|map %0d %0d", p::lib::map["k"], p::lib#(8)::map["k"]);
    // Fixed arrays: declared bounds, and a multi-dimensional path.
    p::lib::arr[6] = 66;
    p::lib#(8)::grid[1][2] = 12;
    $display("T|fixed %0d %0d %0d", p::lib#(8)::arr[6],
             p::lib::grid[1][2], p::lib#(8)::grid[1][2]);
    p::lib::grid[0][1] = 5;
    $display("T|gridw %0d", p::lib#(8)::grid[0][1]);
    // Struct-field element path.
    p::lib::pts.push_back('{f: 7});
    p::lib::pts[0].f = 8;
    $display("T|field %0d", p::lib#(8)::pts[0].f);
    // Whole-collection pattern and dynamic-array allocation.
    p::lib::seqs = '{31, 32};
    $display("T|whole %0d %0d %0d", p::lib#(8)::seqs.size(),
             p::lib::seqs[0], p::lib::seqs[1]);
    p::lib::dyn = new[3];
    p::lib::dyn[2] = 7;
    $display("T|dyn %0d %0d", p::lib#(8)::dyn.size(), p::lib::dyn[2]);
    // Inside the class: bare = current specialization, #() = default.
    p::lib#(16)::seqs.push_back(1);
    $display("T|inside %0d %0d", a.inside_sizes(), b.inside_sizes());
    // §7.4.6: an x/z index is invalid, not index 0.
    xi = 4'bx;
    $display("T|xz %0d %0d", p::lib::seqs[xi], p::lib::seqs[0]);
    xi = 4'bz;
    $display("T|zz %0d", p::lib::seqs[xi]);
    // Selected-row foreach over a queue of queues.
    p::lib#(8)::seqs.delete();
    p::lib::seqs.push_back(3);
    p::lib::seqs.push_back(4);
    n = 0;
    foreach (p::lib::seqs[i]) n += p::lib::seqs[i];
    $display("T|row %0d", n);
  end
endmodule
"#,
    );
    for want in [
        "T|writes 12 21",
        "T|map 5 5",
        "T|fixed 66 12 12",
        "T|gridw 5",
        "T|field 8",
        "T|whole 2 31 32",
        "T|dyn 3 7",
        "T|inside 22 12",
        "T|xz 0 31",
        "T|zz 0",
        "T|row 7",
    ] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
}

/// §26.3: a package variable named like another package's class keeps
/// its own storage — `p1::lib.seqs` is p1's struct variable, not p2's
/// `class lib` static queue — for size, element read, and element
/// write alike.
#[test]
fn package_variable_named_like_a_class_keeps_its_store() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let o = lines(
        r#"
package p1;
  typedef struct { int seqs[$]; } holder_t;
  holder_t lib;
endpackage
package p2;
  class lib #(int W = 8);
    static int seqs[$];
  endclass
endpackage
module top;
  initial begin
    p1::lib.seqs.push_back(7);
    p1::lib.seqs.push_back(8);
    p1::lib.seqs[0] = 70;
    $display("T|collide %0d %0d %0d %0d", p1::lib.seqs.size(),
             p1::lib.seqs[0], p1::lib.seqs[1], p2::lib::seqs.size());
  end
endmodule
"#,
    );
    assert!(
        o.iter().any(|l| l == "T|collide 2 70 8 0"),
        "missing collide line: {o:?}"
    );
}

/// §26.3: the same, when the class is declared in `$unit` (or a module)
/// rather than another package — it has no declaring package, so it
/// must not claim `p1::lib.seqs` from p1's variable for size, element,
/// whole-pattern, or `foreach` access; its own static queue stays its
/// own.
#[test]
fn package_variable_named_like_a_unit_class_keeps_its_store() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let o = lines(
        r#"
package p1;
  typedef struct { int seqs[$]; } holder_t;
  holder_t lib;
endpackage
class lib #(int W = 8);
  static int seqs[$];
endclass
module top;
  initial begin
    int n;
    p1::lib.seqs.push_back(7);
    p1::lib.seqs.push_back(8);
    p1::lib.seqs[0] = 70;
    lib#(8)::seqs.push_back(1);
    $display("T|unit %0d %0d %0d %0d %0d", p1::lib.seqs.size(),
             p1::lib.seqs[0], p1::lib.seqs[1],
             lib#(8)::seqs.size(), lib#(8)::seqs[0]);
    p1::lib.seqs = '{41, 42, 43};
    foreach (p1::lib.seqs[i]) n += p1::lib.seqs[i];
    $display("T|unit-pattern %0d %0d %0d %0d", p1::lib.seqs.size(),
             p1::lib.seqs[2], n, lib#(8)::seqs.size());
  end
endmodule
"#,
    );
    for want in ["T|unit 2 70 8 1 1", "T|unit-pattern 3 43 126 1"] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
    let o = lines(
        r#"
package p1;
  typedef struct { int seqs[$]; } holder_t;
  holder_t lib;
endpackage
module top;
  class lib #(int W = 8);
    static int seqs[$];
  endclass
  initial begin
    p1::lib.seqs.push_back(7);
    p1::lib.seqs.push_back(8);
    p1::lib.seqs[0] = 70;
    $display("T|modclass %0d %0d %0d", p1::lib.seqs.size(),
             p1::lib.seqs[0], p1::lib.seqs[1]);
  end
endmodule
"#,
    );
    assert!(
        o.iter().any(|l| l == "T|modclass 2 70 8"),
        "missing modclass line: {o:?}"
    );
}

/// §26.3 with §8.25.1: same-named classes in two packages are two
/// classes — `p1::lib::seqs` and `p2::lib::seqs` are distinct stores,
/// and each bare spelling names the same store as its parameterized
/// spelling (`p1::lib#(8)::seqs`), for queue elements, fixed and
/// multi-dimensional arrays, whole-pattern assignment, `foreach`, and
/// a reference from inside the class alike.
#[test]
fn same_named_package_classes_keep_distinct_stores() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let o = lines(
        r#"
package p1;
  class lib #(int W = 8);
    static int seqs[$];
    static int grid[2][3];
    static int arr[4];
    function int inside_size();
      return p1::lib::seqs.size();
    endfunction
  endclass
endpackage
package p2;
  class lib #(int W = 8);
    static int seqs[$];
    static int grid[2][3];
    static int arr[4];
  endclass
endpackage
module top;
  initial begin
    int n;
    p1::lib#(8) a = new();
    p1::lib::seqs.push_back(10);
    p1::lib::seqs.push_back(20);
    p2::lib::seqs.push_back(99);
    p2::lib#(8)::seqs.push_back(98);
    p1::lib#(8)::seqs[0] = 11;
    $display("T|twosizes %0d %0d %0d %0d", p1::lib::seqs.size(),
             p2::lib::seqs.size(), p1::lib#(8)::seqs.size(),
             p2::lib#(8)::seqs.size());
    $display("T|twoelems %0d %0d %0d %0d", p1::lib::seqs[0],
             p1::lib::seqs[1], p2::lib::seqs[0], p2::lib::seqs[1]);
    p1::lib::grid[1][2] = 12;
    p2::lib::grid[1][2] = 22;
    p1::lib::arr[3] = 13;
    p2::lib::arr[3] = 23;
    $display("T|twogrid %0d %0d %0d %0d %0d %0d", p1::lib::grid[1][2],
             p2::lib::grid[1][2], p1::lib#(8)::grid[1][2],
             p2::lib#(8)::grid[1][2], p1::lib#(8)::arr[3],
             p2::lib::arr[3]);
    p1::lib::seqs = '{31, 32, 33};
    foreach (p2::lib::seqs[i]) n += p2::lib::seqs[i];
    $display("T|twopattern %0d %0d %0d %0d %0d %0d", p1::lib::seqs.size(),
             p1::lib#(8)::seqs[2], p2::lib::seqs.size(), p2::lib::seqs[0],
             n, a.inside_size());
  end
endmodule
"#,
    );
    for want in [
        "T|twosizes 2 2 2 2",
        "T|twoelems 11 20 99 98",
        "T|twogrid 12 22 12 22 13 23",
        "T|twopattern 3 33 2 99 197 3",
    ] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
    // Associative, dynamic-array, and struct-element stores likewise,
    // and a static initializer runs before the first bare access, not
    // reset by the first parameterized one.
    let o = lines(
        r#"
package p1;
  class lib #(int W = 8);
    static int map[string];
    static int dyn[];
    typedef struct { int f; } pt_t;
    static pt_t pts[$];
  endclass
endpackage
package p2;
  class lib #(int W = 8);
    static int seqs[$] = '{5, 6};
    static int map[string];
    static int dyn[];
    typedef struct { int f; } pt_t;
    static pt_t pts[$];
  endclass
endpackage
module top;
  initial begin
    p2::lib::seqs.push_back(7);
    p1::lib::map["k"] = 5;
    p2::lib::map["k"] = 6;
    p1::lib::dyn = new[3];
    p1::lib::dyn[2] = 7;
    p2::lib::dyn = new[2];
    p2::lib::dyn[1] = 8;
    p1::lib::pts.push_back('{f: 7});
    p1::lib::pts[0].f = 8;
    p2::lib::pts.push_back('{f: 9});
    $display("T|twoinitq %0d %0d %0d %0d", p2::lib::seqs.size(),
             p2::lib#(8)::seqs.size(), p2::lib::seqs[0], p2::lib::seqs[2]);
    $display("T|twomap %0d %0d %0d", p1::lib::map["k"],
             p2::lib::map["k"], p1::lib#(8)::map["k"]);
    $display("T|twodyn %0d %0d %0d %0d", p1::lib#(8)::dyn.size(),
             p1::lib::dyn[2], p2::lib::dyn.size(), p2::lib#(8)::dyn[1]);
    $display("T|twopts %0d %0d %0d", p1::lib#(8)::pts[0].f,
             p2::lib::pts[0].f, p2::lib#(8)::pts.size());
  end
endmodule
"#,
    );
    for want in [
        "T|twoinitq 3 3 5 7",
        "T|twomap 5 6 5",
        "T|twodyn 3 7 2 8",
        "T|twopts 8 9 1",
    ] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
}

/// §8.9: a collection member reached through a class-scope static
/// handle (`svc::m_inst.m_children`, the singleton spelling) is the
/// same store as through the object — size, push_back, element read
/// and foreach alike. The package-qualified arm above it must not
/// shadow this 3-segment shape, and a nested object chain
/// (`a.b.m_children`) keeps resolving through its receiver.
#[test]
fn static_handle_member_collection_resolves_through_class_scope() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let o = lines(
        r#"
class svc;
  static svc m_inst;
  int m_children[$];
  static function svc get();
    if (m_inst == null) m_inst = new();
    return m_inst;
  endfunction
endclass
class inner;
  int m_children[$];
endclass
class outer;
  inner b;
  function new(); b = new(); endfunction
endclass
module top;
  initial begin
    svc s;
    outer a;
    int n;
    s = svc::get();
    s.m_children.push_back(10);
    s.m_children.push_back(20);
    $display("T|size %0d", svc::m_inst.m_children.size());
    svc::m_inst.m_children.push_back(30);
    $display("T|size2 %0d %0d %0d", s.m_children.size(),
             svc::m_inst.m_children[0], svc::m_inst.m_children[2]);
    n = 0;
    foreach (svc::m_inst.m_children[i]) n += svc::m_inst.m_children[i];
    $display("T|foreach %0d", n);
    a = new();
    a.b.m_children.push_back(7);
    $display("T|nested %0d %0d", a.b.m_children.size(), a.b.m_children[0]);
  end
endmodule
"#,
    );
    for want in [
        "T|size 2",
        "T|size2 3 10 30",
        "T|foreach 60",
        "T|nested 1 7",
    ] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
}

/// §12.7.3: a selected row (`a.b.arr[0][j]`, `p::lib::q_of_q[1][j]`)
/// names that row, never the outer collection: `foreach` walks the
/// row's elements, a whole-row assignment lands on the row, and a
/// missing row reads empty — the trailing select is not dropped in
/// favour of the outer key.
#[test]
fn foreach_over_a_selected_row_walks_the_row_not_the_outer() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let o = lines(
        r#"
class inner;
  int arr[2][$];
  int aa[int][$];
endclass
class outer;
  inner b;
  function new(); b = new(); endfunction
endclass
package p;
  class lib #(int W = 8);
    static int q_of_q[$][$];
  endclass
endpackage
module top;
  initial begin
    outer a;
    int n, c;
    a = new();
    a.b.arr[0] = '{1, 2, 3};
    a.b.arr[1] = '{100};
    n = 0; c = 0;
    foreach (a.b.arr[0][j]) begin c++; n += a.b.arr[0][j]; end
    $display("T|row0 %0d %0d", c, n);
    a.b.aa[4].push_back(40);
    a.b.aa[3] = '{30, 31};
    $display("T|aawhole %0d %0d %0d", a.b.aa[3].size(),
             a.b.aa[4].size(), a.b.aa[3][1]);
    $display("T|aamiss %0d", a.b.aa[9].size());
    p::lib::q_of_q.push_back('{1, 2});
    p::lib::q_of_q.push_back('{10, 20, 30});
    n = 0; c = 0;
    foreach (p::lib::q_of_q[1][j]) begin c++; n += p::lib::q_of_q[1][j]; end
    $display("T|pkgrow %0d %0d", c, n);
    $display("T|pkgoob %0d", p::lib::q_of_q[9].size());
  end
endmodule
"#,
    );
    for want in [
        "T|row0 3 6",
        "T|aawhole 2 1 31",
        "T|aamiss 0",
        "T|pkgrow 3 60",
        "T|pkgoob 0",
    ] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
}

/// §8.25.1, §26.3: inside a same-named `$unit` class's non-default
/// specialization, a bare `p1::lib::coll` reference still names
/// `p1::lib`'s DEFAULT specialization — the active specialization
/// (`lib#(16)`, keyed bare) must not be matched against the package
/// class's bare segment and hijack the reference to `p1::lib#(16)`.
/// Foreach, element, size, and push_back in the method all share the
/// default store the outside spellings use.
#[test]
fn unit_class_specialization_does_not_hijack_package_class_scope() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let o = lines(
        r#"
package p1;
  class lib #(int W = 8);
    static int seqs[$];
    static int grid[2][3];
  endclass
endpackage
class lib #(int W = 8);
  function int probe();
    int n = 0;
    foreach (p1::lib::seqs[i]) n += p1::lib::seqs[i];
    foreach (p1::lib::grid[i,j]) n += p1::lib::grid[i][j];
    return n;
  endfunction
  function void push_it(int v);
    p1::lib::seqs.push_back(v);
  endfunction
  function int sz();
    return p1::lib::seqs.size();
  endfunction
endclass
module top;
  initial begin
    lib#(16) u = new();
    p1::lib::seqs.push_back(10);
    p1::lib::seqs.push_back(20);
    p1::lib::grid[1][2] = 7;
    $display("T|hijack %0d %0d", u.probe(), u.sz());
    u.push_it(30);
    $display("T|hijack2 %0d %0d %0d", p1::lib::seqs.size(),
             p1::lib#(16)::seqs.size(), p1::lib::seqs[2]);
  end
endmodule
"#,
    );
    for want in ["T|hijack 37 2", "T|hijack2 3 0 30"] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
}

/// §26.3, §8.25.1: a colliding package class's static collections
/// accessed from a module function, another class's method, and the
/// class's own non-default specialization method. Those contexts carry
/// the reference unflattened (`MemberAccess(Ident(["p1::lib"]), m)`),
/// where a whole-collection pattern assignment was silently dropped,
/// an associative member resolved to its bare name, and `size()` read
/// a sig-less store. Inside `p1::lib#(16)` the bare scope names the
/// current specialization; elsewhere the default.
#[test]
fn colliding_package_class_scope_from_functions_and_methods() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let o = lines(
        r#"
package p1;
  class lib #(int W = 8);
    static int seqs[$];
    static int map[string];
    static int arr[4] = '{1, 2, 3, 4};
    typedef struct { int f; } pt_t;
    static pt_t pts[$];
    function void own16();
      p1::lib::seqs = '{41, 42};
      p1::lib::map["k"] = 43;
      p1::lib::pts.push_back('{f: 44});
      p1::lib::pts[0].f = 45;
    endfunction
  endclass
endpackage
package p2;
  class lib #(int W = 8);
    static int seqs[$];
  endclass
endpackage
class other;
  function void go();
    p1::lib::seqs = '{51, 52, 53};
    p1::lib::map["k"] = 54;
    p1::lib::pts.push_back('{f: 55});
    p1::lib::pts[0].f = 56;
  endfunction
  function int rd();
    return p1::lib::map["k"] + p1::lib::pts[0].f + p1::lib::seqs.size();
  endfunction
endclass
module top;
  int map[string];
  function void modfn();
    p1::lib::seqs = '{31, 32, 33};
    p1::lib::map["k"] = 34;
    p1::lib::pts.push_back('{f: 35});
    p1::lib::pts[0].f = 36;
    p1::lib::arr[0] = 99;
  endfunction
  function int modrd();
    automatic int e = p1::lib::map.exists("k");
    return p1::lib::map["k"] + p1::lib::map.num() + e
         + p1::lib::pts[0].f + p1::lib::seqs.size();
  endfunction
  initial begin
    other o = new();
    p1::lib#(16) s16 = new();
    modfn();
    $display("T|modfn %0d %0d %0d %0d %0d %0d", p1::lib::seqs.size(),
             p1::lib#(8)::seqs[2], p1::lib#(8)::map["k"],
             p1::lib#(8)::pts[0].f, p1::lib#(8)::arr[0],
             p1::lib#(8)::arr[1]);
    $display("T|modrd %0d", modrd());
    o.go();
    $display("T|other %0d %0d %0d %0d", p1::lib::seqs.size(),
             p1::lib#(8)::map["k"], p1::lib#(8)::pts[0].f, o.rd());
    s16.own16();
    $display("T|own16 %0d %0d %0d %0d %0d %0d", p1::lib#(16)::seqs.size(),
             p1::lib#(16)::seqs[1], p1::lib#(16)::map["k"],
             p1::lib#(16)::pts[0].f, p1::lib::seqs.size(),
             p1::lib#(8)::map["k"]);
  end
endmodule
"#,
    );
    for want in [
        "T|modfn 3 33 34 36 99 2",
        "T|modrd 75",
        "T|other 3 54 56 113",
        "T|own16 2 42 43 45 3 54",
    ] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
}

/// §7.8: a static associative array's element key may itself contain
/// `::` (`map["pkg::foo"]`). The store name then carries the key
/// (`D#16::sq[pkg::foo]` for a queue row), and resolving the element
/// type must not split the class/member at the key's `::` — a struct
/// row pushed under such a key read back as a packed garbage value.
/// Real and 4-state elements keep their §6.8 defaults under the key.
#[test]
fn static_assoc_element_key_containing_scope_separator() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let o = lines(
        r#"
class D #(int W = 8);
  typedef struct { int f; real g; } pt_t;
  static pt_t sq[string][$];
  static real rmap[string];
  static logic signed [7:0] lmap[string];
endclass
module top;
  initial begin
    $display("T|defaults %f %b", D#(16)::rmap["pkg::foo"],
             D#(16)::lmap["pkg::foo"]);
    D#(16)::sq["pkg::foo"].push_back('{f: 6, g: 1.5});
    D#(16)::rmap["pkg::foo"] = 2.5;
    D#(16)::lmap["pkg::foo"] = -3;
    $display("T|row %0d %f %0d", D#(16)::sq["pkg::foo"][0].f,
             D#(16)::sq["pkg::foo"][0].g, D#(16)::sq["pkg::foo"].size());
    $display("T|elems %f %0d", D#(16)::rmap["pkg::foo"],
             D#(16)::lmap["pkg::foo"]);
  end
endmodule
"#,
    );
    for want in [
        "T|defaults 0.000000 xxxxxxxx",
        "T|row 6 1.500000 1",
        "T|elems 2.500000 -3",
    ] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
}

/// §8.3/§23.8: a class property named like a class shadows the class
/// name in a method body — `C.seqs` is the property's member, never the
/// static `C::seqs`, for reads, collection calls and pattern assignment.
#[test]
fn class_property_named_like_a_class_shadows_class_scope() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let o = lines(
        r#"
class C;
  static int seqs[$];
endclass
class other;
  int seqs[$];
  function new();
    seqs.push_back(1);
  endfunction
endclass
class D;
  other C;
  function new();
    C = new();
  endfunction
  function void go();
    C.seqs.push_back(7);
    $display("T|read %0d %0d", C.seqs.size(), C.seqs[1]);
    C.seqs = '{9, 10};
    $display("T|pattern %0d %0d", C.seqs.size(), C.seqs[0]);
  endfunction
endclass
module top;
  initial begin
    D d = new();
    d.go();
    $display("T|static %0d", C::seqs.size());
  end
endmodule
"#,
    );
    for want in ["T|read 2 7", "T|pattern 2 9", "T|static 0"] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
}

/// §8.9/§10.9: a whole-array pattern assigned through a package class
/// scope to a fixed-size static array writes the shared store — the
/// colliding-package (unflattened) and single-package spellings alike,
/// in a module function and at module scope.
#[test]
fn fixed_static_array_pattern_through_package_class_scope() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let o = lines(
        r#"
package p1;
  class lib #(int W = 8);
    static int arr[4];
    static int desc[3:1];
  endclass
endpackage
package p2;
  class lib #(int W = 8);
    static int arr[4];
  endclass
endpackage
module top;
  function void f();
    p1::lib::arr = '{1, 2, 3, 4};
    p1::lib::desc = '{7, 8, 9};
  endfunction
  initial begin
    f();
    $display("T|fixed %0d %0d %0d", p1::lib#(8)::arr[3], p1::lib::arr[0],
             p2::lib::arr[0]);
    $display("T|desc %0d %0d", p1::lib::desc[3], p1::lib::desc[1]);
    p1::lib::arr = '{0: 1, default: 9};
    $display("T|keyed %0d %0d %0d", p1::lib::arr[0], p1::lib::arr[1],
             p1::lib::arr[3]);
    p1::lib::arr = '{default: 5};
    $display("T|default %0d %0d", p1::lib::arr[0], p1::lib::arr[3]);
  end
endmodule
"#,
    );
    for want in ["T|fixed 4 1 0", "T|desc 7 9", "T|keyed 1 9 9", "T|default 5 5"] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
}

/// §8.3/§8.23/§26.3: explicit scope resolution reaches the class scope
/// even when a property shadows the class name — `C::seqs` is the static,
/// `C.seqs` the property's member, on collection calls, reads, element
/// reads, pattern assignment, scalar statics, constants and foreach;
/// package scope and `$unit` scope likewise.
#[test]
fn explicit_class_scope_bypasses_shadowing_property() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let o = lines(
        r#"
package p;
  class lib;
    static int seqs[$];
  endclass
endpackage
class C;
  static int seqs[$];
  static int cnt;
  static int fixed[2];
  localparam int K = 42;
  static function int f(); return 7; endfunction
endclass
class other;
  int seqs[$];
  int cnt;
  function int f(); return 9; endfunction
endclass
class D;
  other C;
  other lib;
  function new();
    C = new();
    lib = new();
  endfunction
  task automatic inc(ref int x); x++; endtask
  function int qsum(int q[$]);
    int s = 0;
    foreach (q[i]) s += q[i];
    return s;
  endfunction
  function void go();
    int s = 0;
    C::seqs.push_back(7);
    C.seqs.push_back(9);
    $display("T|call %0d %0d %0d %0d", C::seqs.size(), C.seqs.size(),
             C::seqs[0], C.seqs[0]);
    C::seqs = '{5, 6};
    C.seqs = '{10};
    foreach (C::seqs[i]) s += C::seqs[i];
    $display("T|pattern %0d %0d %0d", C::seqs.size(), C.seqs.size(), s);
    $display("T|arg %0d %0d", qsum(C::seqs), qsum(C.seqs));
    C::cnt = 3;
    C.cnt = 4;
    C::fixed = '{8, 9};
    $display("T|scalar %0d %0d %0d %0d", C::cnt, C.cnt, C::K, C::fixed[1]);
    C.cnt = 10;
    inc(C::cnt);
    C::seqs[0] = 50;
    C.seqs[0] = 60;
    $display("T|ref %0d %0d %0d %0d", C::cnt, C.cnt, C::seqs[0], C.seqs[0]);
    p::lib::seqs.push_back(11);
    lib.seqs.push_back(12);
    $display("T|pkg %0d %0d", p::lib::seqs.size(), lib.seqs.size());
    $display("T|unit %0d", $unit::C::seqs.size());
    $display("T|staticcall %0d %0d", C::f(), C.f());
  endfunction
endclass
module top;
  initial begin
    D d = new();
    d.go();
  end
endmodule
"#,
    );
    for want in [
        "T|call 1 1 7 9",
        "T|pattern 2 1 11",
        "T|arg 11 10",
        "T|scalar 3 4 42 9",
        "T|ref 4 10 50 60",
        "T|pkg 1 1",
        "T|unit 2",
        "T|staticcall 7 9",
    ] {
        assert!(o.iter().any(|l| l == want), "missing `{want}`: {o:?}");
    }
}
