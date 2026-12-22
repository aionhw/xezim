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
