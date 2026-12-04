//! IEEE 1800-2023 §8.23: in a method, `base::prop` names the current
//! object's property as declared in `base` (or the nearest class above it
//! that declares it): reads with selects and members, method calls through
//! it, and writes (`=`, `+=`, `++`). Expected values match the reference
//! simulator.

#[test]
fn class_qualified_property_selects_calls_and_writes() {
    let sim = xezim::simulate(
        r#"typedef struct { int f; int g; } pair_t;
class leaf; int v = 7; function int get(); return v; endfunction endclass
class storage;
  int depth;
  int arr[4];
  pair_t s;
  leaf obj;
  static int shared_tag = 12;
  function new(int d); depth = d; arr[1] = d*2; s.f = d+3; obj = new; obj.v = d+4; endfunction
endclass
class bank extends storage;
  int depth;
  function new(int d); super.new(d); depth = d + 1; endfunction
endclass
class rom extends bank;
  int depth;
  function new(int d); super.new(d); depth = d + 2; endfunction
  function int base_depth(); return storage::depth; endfunction
  function int local_depth(); return bank::depth; endfunction
  function int own_depth(); return rom::depth; endfunction
  function int arr1(); return storage::arr[1]; endfunction
  function int sf(); return storage::s.f; endfunction
  function int objv(); return storage::obj.v; endfunction
  function int objget(); return storage::obj.get(); endfunction
  function void wr(int x); storage::depth = x; bank::depth += 1; endfunction
  function int sum(); return storage::depth + bank::depth * 10; endfunction
  task automatic t(output int o); #1 o = storage::depth; endtask
  function void inc(); storage::depth++; endfunction
endclass
class rom2 extends rom;
  function new(int d); super.new(d); endfunction
  function int gp(); return storage::depth; endfunction
  function int sup(); return super.depth; endfunction
endclass
module top;
  rom a; rom2 b; int o;
  initial begin
    a = new(100); b = new(200);
    $display("T|rd %0d %0d %0d", a.base_depth(), a.local_depth(), a.own_depth());
    $display("T|sel %0d %0d %0d %0d", a.arr1(), a.sf(), a.objv(), a.objget());
    a.wr(5); $display("T|wr %0d %0d %0d", a.base_depth(), a.local_depth(), a.own_depth());
    a.inc(); $display("T|inc %0d sum %0d", a.base_depth(), a.sum());
    $display("T|b %0d %0d %0d", b.gp(), b.sup(), b.base_depth());
    a.t(o); $display("T|task %0d", o);
    $finish;
  end
endmodule
"#,
        100,
    )
    .expect("simulate");
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(
        lines,
        [
            "T|rd 100 101 102",
            "T|sel 200 103 104 104",
            "T|wr 5 102 102",
            "T|inc 6 sum 1026",
            "T|b 200 202 200",
            "T|task 6",
        ]
    );
}
