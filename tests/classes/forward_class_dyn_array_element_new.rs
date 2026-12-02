//! §6.18, §7.5.1, §8.7: `arr[i] = new(args)` on an element of a dynamic
//! array of handles of a class declared first with `typedef class C;`
//! constructs the element; it is not the dynamic-array `new[n]` of a row
//! (#1722). The forward declaration left a `Void` placeholder under the
//! class name, so the element type no longer read as a class and the first
//! constructor argument was taken for a row size. The design is the
//! reporter's (git-hevangel); the reference simulator prints `PASS` for all
//! 28 checks.

const SRC: &str = r#"
// The statement `arr[i] = new(args)` on an element of a dynamic array of handles
// of a class declared first with `typedef class C;` (IEEE 1800-2023 6.18), in
// the positions a testbench writes it. The element is a handle built by the
// constructor of its class (8.7); only `arr[i] = new[n]` on an array of
// dynamic arrays sizes a row (7.5.1). Every shape stores two elements, so the
// build that reads the first constructor argument as a row size leaves them
// null, and checks the handles and the values the constructors stored.
// Names are short on purpose: a build that reads one as a row size then asks for
// a few tens of thousands of elements, not billions (see forward_class_element_new_long_name.sv).
// Controls: collections that never took the row path, a class with no forward
// declaration, and real rows sized with `new[n]` next to the handles.
// Self-checking: prints PASS or FAIL per check, then $finish.
//
//   xezim --no-cache --simulate -s top forward_class_element_new_forms.sv
typedef class item_t;
typedef class tagged_t;
typedef class kid_t;
typedef class num_t;
typedef class alias_base_t;

class item_t;
  string name;
  function new(string n = "");
    name = n;
  endfunction
endclass

class tagged_t #(type T = int, int W = 4);
  string name;
  T      val;
  function new(string n = "");
    name = n;
  endfunction
endclass

class kid_t extends item_t;
  function new(string n = "");
    super.new(n);
  endfunction
endclass

// a constructor whose only argument is an integer: the value is read as the
// row size on an affected build
class num_t;
  int id;
  function new(int i);
    id = i;
  endfunction
endclass

class alias_base_t;
  string name;
  function new(string n = "");
    name = n;
  endfunction
endclass
typedef alias_base_t alias_t;

// declared once, never forward-declared: the control
class plain_t;
  string name;
  function new(string n = "");
    name = n;
  endfunction
endclass

package ev_pkg;
  typedef class ev_t;
  class ev_t;
    string name;
    function new(string n = "");
      name = n;
    endfunction
  endclass
endpackage

class owner_t;
  item_t              items[];
  item_t              late[];
  item_t              this_items[];
  num_t               nums[];
  tagged_t            tags[];
  tagged_t #(byte, 2) btags[];
  kid_t               kids[];
  plain_t             plains[];
  alias_t             aliased[];
  ev_pkg::ev_t        evs[];
  item_t              grid[][];
  item_t              fx2[2][];
  item_t              aa2[string][];
  int                 rows[][];
  item_t              q[$];
  item_t              fx[3];
  item_t              aa[string];
  static item_t       sitems[];
  int                 no_arg_count;
  item_t              noarg[];

  function void build();
    item_t t;
    items = new[2];
    foreach (items[i]) items[i] = new($sformatf("i%0d", i));
    this_items = new[2];
    this.this_items[0] = new("t0");
    this.this_items[1] = new("t1");
    nums = new[2];
    foreach (nums[i]) nums[i] = new(i + 7);
    tags = new[2];
    foreach (tags[i]) tags[i] = new($sformatf("g%0d", i));
    btags = new[2];
    foreach (btags[i]) btags[i] = new($sformatf("b%0d", i));
    kids = new[2];
    foreach (kids[i]) kids[i] = new($sformatf("k%0d", i));
    plains = new[2];
    foreach (plains[i]) plains[i] = new($sformatf("p%0d", i));
    aliased = new[2];
    foreach (aliased[i]) aliased[i] = new($sformatf("y%0d", i));
    evs = new[2];
    foreach (evs[i]) evs[i] = new($sformatf("v%0d", i));
    sitems = new[2];
    foreach (sitems[i]) sitems[i] = new($sformatf("s%0d", i));
    noarg = new[2];
    noarg[0] = new;
    noarg[1] = new();
    // an array of dynamic arrays: the rows are sized, the elements are built
    grid = new[2];
    grid[0] = new[3];
    grid[1] = new[3];
    grid[0][1] = new("r1");
    grid[1][2] = new("r2");
    fx2[1] = new[4];
    fx2[1][3] = new("f1");
    aa2["k"] = new[2];
    aa2["k"][1] = new("a1");
    rows = new[2];
    foreach (rows[i]) rows[i] = new[i + 3];
    // collections that are not rows of a dynamic array
    t = new("q0");
    q.push_back(t);
    t = new("q1");
    q.push_back(t);
    fx[1] = new("f1");
    aa["k"] = new("a0");
  endfunction

  task build_late();
    late = new[2];
    #1;
    foreach (late[i]) late[i] = new($sformatf("l%0d", i));
  endtask
endclass

class derived_owner_t extends owner_t;
  item_t inherited_user[];
  function void build_derived();
    inherited_user = new[2];
    foreach (inherited_user[i]) inherited_user[i] = new($sformatf("d%0d", i));
    // an inherited property, written from the derived class
    items = new[2];
    foreach (items[i]) items[i] = new($sformatf("n%0d", i));
  endfunction
endclass

module top;
  owner_t         o;
  derived_owner_t d;
  item_t          mod_items[];
  item_t          mod_grid[][];
  item_t          reassigned[];
  alias_t         mod_aliased[];
  int             passes, fails;

  function automatic item_t local_array_second();
    item_t loc[];
    loc = new[2];
    foreach (loc[i]) loc[i] = new($sformatf("c%0d", i));
    return loc[1];
  endfunction

  function automatic item_t local_grid_element();
    item_t g[][];
    g = new[2];
    g[1] = new[3];
    g[1][2] = new("g2");
    return g[1][2];
  endfunction

  task automatic check(string what, bit ok);
    if (ok) begin
      passes++;
      $display("PASS %s", what);
    end else begin
      fails++;
      $display("FAIL %s", what);
    end
  endtask

  initial begin
    item_t one;
    o = new();
    d = new();
    o.build();
    o.build_late();
    d.build_derived();

    check("class property array, in a function",
          o.items.size() == 2 && o.items[1] != null && o.items[1].name == "i1");
    check("class property array, in a task after a delay",
          o.late.size() == 2 && o.late[1] != null && o.late[1].name == "l1");
    check("class property array, written through this",
          o.this_items.size() == 2 && o.this_items[0] != null && o.this_items[1] != null
          && o.this_items[1].name == "t1");
    check("class whose constructor takes only an integer",
          o.nums.size() == 2 && o.nums[1] != null && o.nums[1].id == 8);
    check("forward-declared parameterized class, default parameters",
          o.tags.size() == 2 && o.tags[1] != null && o.tags[1].name == "g1");
    check("forward-declared parameterized class, a specialization as the element type",
          o.btags.size() == 2 && o.btags[1] != null && o.btags[1].name == "b1");
    check("forward-declared derived class",
          o.kids.size() == 2 && o.kids[1] != null && o.kids[1].name == "k1");
    check("class declared in a package with a forward typedef there",
          o.evs.size() == 2 && o.evs[1] != null && o.evs[1].name == "v1");
    check("static class property array",
          o.sitems.size() == 2 && o.sitems[1] != null && o.sitems[1].name == "s1");
    check("typedef alias of a forward-declared class",
          o.aliased.size() == 2 && o.aliased[1] != null && o.aliased[1].name == "y1");
    check("no constructor arguments, new and new()",
          o.noarg.size() == 2 && o.noarg[0] != null && o.noarg[1] != null);
    check("property inherited from a base class, written in the derived class",
          d.items.size() == 2 && d.items[1] != null && d.items[1].name == "n1");
    check("derived class's own property array",
          d.inherited_user.size() == 2 && d.inherited_user[1] != null
          && d.inherited_user[1].name == "d1");
    check("element of a row of an array of dynamic arrays",
          o.grid.size() == 2 && o.grid[0].size() == 3 && o.grid[0][1] != null
          && o.grid[0][1].name == "r1" && o.grid[1][2] != null && o.grid[1][2].name == "r2");
    check("element of a row of a fixed-size array of dynamic arrays",
          o.fx2[1].size() == 4 && o.fx2[1][3] != null && o.fx2[1][3].name == "f1");
    check("element of a row of an associative array of dynamic arrays",
          o.aa2["k"].size() == 2 && o.aa2["k"][1] != null && o.aa2["k"][1].name == "a1");
    check("rows of an array of int dynamic arrays are still sized with new[n]",
          o.rows.size() == 2 && o.rows[0].size() == 3 && o.rows[1].size() == 4);
    check("queue element built by new",
          o.q.size() == 2 && o.q[1] != null && o.q[1].name == "q1");
    check("fixed array element built by new",
          o.fx[1] != null && o.fx[1].name == "f1");
    check("associative array element built by new",
          o.aa.size() == 1 && o.aa["k"] != null && o.aa["k"].name == "a0");
    check("class that has no forward declaration (control)",
          o.plains.size() == 2 && o.plains[1] != null && o.plains[1].name == "p1");

    mod_items = new[2];
    foreach (mod_items[i]) mod_items[i] = new($sformatf("m%0d", i));
    check("module array",
          mod_items.size() == 2 && mod_items[0] != null && mod_items[1] != null
          && mod_items[1].name == "m1");
    mod_grid = new[2];
    mod_grid[1] = new[3];
    mod_grid[1][2] = new("m2");
    check("module array of dynamic arrays: row sized, element built",
          mod_grid.size() == 2 && mod_grid[1].size() == 3 && mod_grid[1][2] != null
          && mod_grid[1][2].name == "m2");
    one = local_grid_element();
    check("automatic local array of dynamic arrays",
          one != null && one.name == "g2");
    mod_aliased = new[2];
    foreach (mod_aliased[i]) mod_aliased[i] = new($sformatf("z%0d", i));
    check("module array through a typedef alias",
          mod_aliased.size() == 2 && mod_aliased[1] != null && mod_aliased[1].name == "z1");
    one = local_array_second();
    check("automatic local array in a function",
          one != null && one.name == "c1");
    reassigned = new[1];
    reassigned[0] = new("x1");
    reassigned[0] = new("x2");
    check("element built twice keeps the second object",
          reassigned[0] != null && reassigned[0].name == "x2");
    reassigned = new[3](reassigned);
    reassigned[2] = new("x3");
    check("element built after the array grew with new[n](src)",
          reassigned.size() == 3 && reassigned[0].name == "x2"
          && reassigned[2] != null && reassigned[2].name == "x3");

    $display("SUMMARY %0d PASS, %0d FAIL", passes, fails);
    $finish;
  end
endmodule
"#;

fn check(lines: &[&str]) {
    let fails: Vec<_> = lines.iter().filter(|l| l.starts_with("FAIL")).collect();
    assert!(fails.is_empty(), "{fails:?}");
    assert_eq!(lines.iter().filter(|l| l.starts_with("PASS")).count(), 28);
    assert!(lines.contains(&"SUMMARY 28 PASS, 0 FAIL"), "{lines:?}");
}

#[test]
fn forward_class_dyn_array_element_new() {
    let result = xezim::simulate(SRC, 1_000).unwrap();
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|entry| entry.message.as_str())
        .collect();
    check(&lines);
}

#[test]
fn forward_class_dyn_array_element_new_interpreted() {
    let path = std::env::temp_dir().join(format!(
        "xezim_forward_class_element_new_{}.sv",
        std::process::id()
    ));
    std::fs::write(&path, SRC).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--simulate", "-s", "top"])
        .arg(&path)
        .env("XEZIM_COMPILE_METHODS", "0")
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<_> = stdout.lines().collect();
    check(&lines);
}

/// Neighbouring forms: a forward declaration after the definition, a class
/// forward-declared in a package (used through an import and from the
/// package), a class body's forward declaration of a nested class (used
/// after and before the nested definition), and other uses of a
/// forward-declared class. Expected lines are the reference simulator's.
const NEIGHBOURS: &str = r#"
class late_t;
  string name;
  function new(string n = ""); name = n; endfunction
endclass
typedef class late_t;  // forward declaration after the definition (§6.18)

package p;
  typedef class pe_t;
  class holder_t;
    pe_t arr[];
    function void build();
      arr = new[2];
      foreach (arr[i]) arr[i] = new($sformatf("h%0d", i));
    endfunction
  endclass
  class pe_t;
    string name;
    function new(string n = ""); name = n; endfunction
  endclass
endpackage

class outer_t;
  typedef class inner_t;
  class inner_t;
    string name;
    function new(string n = ""); name = n; endfunction
  endclass
  inner_t xs[];
  function void build();
    xs = new[2];
    foreach (xs[i]) xs[i] = new($sformatf("n%0d", i));
  endfunction
endclass

class early_t;
  typedef class inner_t;
  inner_t xs[];
  function void build();
    xs = new[2];
    foreach (xs[i]) xs[i] = new($sformatf("e%0d", i));
  endfunction
  class inner_t;
    string name;
    function new(string n = ""); name = n; endfunction
  endclass
endclass

typedef class fw_t;
class fw_t;
  static int count;
  string name;
  fw_t next;
  function new(string n = ""); name = n; count++; endfunction
  static function fw_t make(string n); fw_t t = new(n); return t; endfunction
endclass

module top;
  import p::*;
  late_t l[];
  pe_t pa[];
  holder_t h;
  outer_t o;
  early_t e;
  fw_t f[];
  fw_t q[$];
  fw_t one;
  initial begin
    l = new[2];
    foreach (l[i]) l[i] = new($sformatf("l%0d", i));
    $display("T|after-def %s", l[1] == null ? "null" : l[1].name);
    pa = new[2];
    foreach (pa[i]) pa[i] = new($sformatf("p%0d", i));
    $display("T|imported %s", pa[1] == null ? "null" : pa[1].name);
    h = new; h.build();
    $display("T|pkg holder %s", h.arr[1] == null ? "null" : h.arr[1].name);
    o = new; o.build();
    $display("T|nested %s", o.xs[1] == null ? "null" : o.xs[1].name);
    e = new; e.build();
    $display("T|nested before definition %s", e.xs[1] == null ? "null" : e.xs[1].name);
    f = new[2];
    f[0] = fw_t::make("m0");
    f[1] = new("m1");
    f[1].next = f[0];
    $display("T|static make %s %s %0d", f[0].name, f[1].next.name, fw_t::count);
    one = new("o");
    q.push_back(one);
    $display("T|queue %s", q[0].name);
    $display("T|typename %s", $typename(one));
  end
endmodule
"#;

#[test]
fn forward_class_neighbouring_forms() {
    let result = xezim::simulate(NEIGHBOURS, 1_000).unwrap();
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|entry| entry.message.as_str())
        .collect();
    assert_eq!(
        lines,
        [
            "T|after-def l1",
            "T|imported p1",
            "T|pkg holder h1",
            "T|nested n1",
            "T|nested before definition e1",
            "T|static make m0 m0 2",
            "T|queue o",
            "T|typename class fw_t",
        ]
    );
}
