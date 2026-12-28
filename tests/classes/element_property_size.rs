//! §8.5 / §7.10.2.1: a bare `.size` after a queue or dynamic-array element
//! selects the handle's property; the queue's `size()` method belongs to the
//! queue itself, not to each selected element.

#[test]
fn element_property_not_collection_size() {
    let sim = xezim::simulate(
        r#"
class item;
  int size = 3;
endclass

class c;
  function int get_queue(item q[$]);
    foreach (q[i]) return q[i].size;
  endfunction

  function int get_dynamic(item d[]);
    foreach (d[i]) return d[i].size;
  endfunction
endclass

module top;
  c o = new;
  item t = new;
  item q[$];
  item d[];
  int n, m;

  initial begin
    q.push_back(t);
    d = new[1];
    d[0] = t;
    n = o.get_queue(q);
    m = o.get_dynamic(d);
    $display("T|%0d %0d", n, m);
    if (n == 3 && m == 3) $display("TEST PASSED");
    else $display("TEST FAILED: q=%0d d=%0d", n, m);
  end
endmodule
"#,
        100,
    )
    .unwrap();

    let messages: Vec<_> = sim.output.iter().map(|line| line.message.trim()).collect();
    assert!(messages.contains(&"T|3 3"), "{messages:?}");
    assert!(messages.contains(&"TEST PASSED"), "{messages:?}");
}
