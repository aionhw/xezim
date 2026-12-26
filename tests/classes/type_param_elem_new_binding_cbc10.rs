//! IEEE 1800-2017 §8.25, §8.7: `pool[key] = new` on a collection whose
//! element type is a type parameter (`T pool[KEY]`) builds the class `T`
//! binds, with that binding's own arguments. A local named `pool` in another
//! specialization's static method (`holder_c #(string, wrap_c #(T)) pool`,
//! the shape of UVM's `uvm_config_db::set`) used to lend its arguments, so the
//! element `queue_c #(item_c)` bound `T` to `string`, and the class-object
//! collector then freed the item its queue still held.
use xezim::simulate;

#[test]
fn type_param_element_new_keeps_its_binding() {
    let out: Vec<String> = simulate(
        r#"class item_c; int v; endclass
class holder_c #(type KEY = int, type T = int); T m[KEY]; endclass
class wrap_c #(type T = int); T x; endclass
class cfg_c #(type T = int);
  static function void set(T val);
    holder_c #(string, wrap_c #(T)) pool;
    pool = new;
  endfunction
endclass
class queue_c #(type T = int);
  T queue[$];
  function string tn(); T x; return $typename(x); endfunction
endclass
class pool_c #(type KEY = int, type T = int);
  T pool[KEY];
  function T get(KEY key);
    if (!pool.exists(key)) pool[key] = new;
    return pool[key];
  endfunction
endclass
module top;
  initial begin
    pool_c #(string, queue_c #(item_c)) p = new;
    queue_c #(item_c) q;
    item_c it;
    cfg_c #(string)::set("s");
    q = p.get("k");
    it = new; it.v = 7; q.queue.push_back(it);
    it = null;
    $display("R %s", q.tn());
    repeat (30000) begin item_c g = new; end
    #1;
    q = p.get("k");
    $display("R %0d %0d", q.queue.size(), q.queue[0].v);
  end
endmodule
"#,
        10_000,
    )
    .expect("simulate")
    .output
    .iter()
    .map(|l| l.message.clone())
    .filter(|m| m.starts_with("R "))
    .collect();
    assert_eq!(out, ["R class item_c", "R 1 7"]);
}

/// §8.11: `this.x = new` and `this.x[i] = new` build the class that the type
/// parameter binds, with its arguments, like the same assignment without
/// `this.`, also from outside and for a property a derived class inherits.
/// They built the class with its default arguments.
#[test]
fn type_param_property_new_through_this_keeps_its_arguments() {
    let out: Vec<String> = simulate(
        r#"
package p;
  class q_c #(type T = int);
    int t;
    function new(int k = 3); t = k; endfunction
    function int w(); return $bits(T) * 100 + t; endfunction
  endclass
  class pool #(type K = int, type T = int);
    T one; T m[K]; T arr[2];
    function new(int x = 0); if (x) this.one = new(x); endfunction
    function T a(); this.one = new(4); return this.one; endfunction
    function T b(T one); this.one = new; return this.one; endfunction
    function T c(K k); this.m[k] = new(5); return this.m[k]; endfunction
    function T d(); this.arr[1] = new; return this.arr[1]; endfunction
  endclass
  class dp extends pool #(string, q_c #(shortint));
    function int h(); this.one = new(9); return this.one.w(); endfunction
  endclass
endpackage
module top;
  import p::*;
  typedef q_c #(byte) qb;
  initial begin
    pool #(string, qb) a; pool #(string, q_c #(longint)) b; dp d; qb r; q_c #(shortint) s; q_c #(longint) l;
    a = new(2); $display("R %0d", a.one.w());
    r = a.a(); $display("R a %0d", r.w());
    r = a.b(null); $display("R b %0d", r.w());
    r = a.c("x"); $display("R c %0d", r.w());
    r = a.d(); $display("R d %0d", r.w());
    a.one = new; $display("R out %0d", a.one.w());
    b = new; l = b.a(); $display("R l %0d", l.w());
    b.m["k"] = new(1); l = b.m["k"]; $display("R lm %0d", l.w());
    d = new; $display("R h %0d", d.h());
    s = d.a(); $display("R da %0d", s.w());
    s = d.c("y"); $display("R dc %0d", s.w());
  end
endmodule
"#,
        10_000,
    )
    .expect("simulate")
    .output
    .iter()
    .map(|l| l.message.clone())
    .collect();
    assert_eq!(
        out,
        [
            "R 802", "R a 804", "R b 803", "R c 805", "R d 803", "R out 803", "R l 6404",
            "R lm 6401", "R h 1609", "R da 1604", "R dc 1605",
        ]
    );
}
