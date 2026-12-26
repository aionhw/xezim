//! §11.4.11, §8.4: a conditional whose operands are class handles (or
//! `null`) yields a handle, which has no integral width. An arm that reads a
//! collection element of class type (`aa[k]`, `q[i]`) has no width entry,
//! and the compiled conditional resized both arms to that arm's inferred
//! 1-bit self-width, so the result named a different object. UVM 1.2's
//! factory reads its instance-override queue as
//! `qc = m_inst_override_queues.exists(t) ? m_inst_override_queues[t] : null`,
//! so `set_inst_override_by_type` stopped replacing the component.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100).unwrap();
    sim.output
        .iter()
        .map(|line| line.message.trim().to_string())
        .collect()
}

/// Compiled class methods (each has a loop) read collection elements of class
/// type through a conditional, keyed by an integer and by a class handle.
#[test]
fn conditional_collection_element_handle_keeps_its_object() {
    let out = lines(
        r#"
class item; int v; endclass
class bucket; item queue[$]; int tag; endclass
class key_t; endclass
class store;
  bucket by_int[int];
  bucket by_key[key_t];
  bucket rows[$];
  item seen[$];
  function void add(int k, key_t kk, int tag);
    item it = new;
    bucket b = new;
    b.tag = tag;
    b.queue.push_back(it);
    by_int[k] = b;
    by_key[kk] = b;
    rows.push_back(b);
  endfunction
  function int by_int_tag(int k);
    bucket qc;
    qc = by_int.exists(k) ? by_int[k] : null;
    foreach (seen[i]) begin end
    if (qc == null) return -1;
    return qc.tag * 10 + qc.queue.size();
  endfunction
  function int by_key_tag(key_t k);
    bucket qc;
    qc = by_key.exists(k) ? by_key[k] : null;
    for (int i = 0; i < 1; i++) begin end
    if (qc == null) return -1;
    return qc.tag * 10 + qc.queue.size();
  endfunction
  function int row_tag(int i);
    bucket qc;
    qc = (i < rows.size()) ? rows[i] : null;
    foreach (seen[j]) begin end
    if (qc == null) return -1;
    return qc.tag;
  endfunction
  function bit same_as_element(int k);
    for (int i = 0; i < 1; i++) begin end
    return (by_int.exists(k) ? by_int[k] : null) == by_int[k];
  endfunction
endclass
module top;
  initial begin
    store s = new;
    key_t k0 = new, k1 = new, miss = new;
    s.add(2, k0, 6);
    s.add(3, k1, 7);
    $display("int %0d %0d %0d", s.by_int_tag(2), s.by_int_tag(3), s.by_int_tag(9));
    $display("key %0d %0d %0d", s.by_key_tag(k0), s.by_key_tag(k1), s.by_key_tag(miss));
    $display("row %0d %0d %0d", s.row_tag(0), s.row_tag(1), s.row_tag(5));
    $display("same %0d %0d", s.same_as_element(2), s.same_as_element(3));
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        ["int 61 71 -1", "key 61 71 -1", "row 6 7 -1", "same 1 1"]
    );
}

/// The same conditional in procedural module code.
#[test]
fn conditional_collection_element_handle_in_module_code() {
    let out = lines(
        r#"
class bucket; int tag; endclass
module top;
  bucket by_int[int];
  bucket rows[$];
  bucket h;
  initial begin
    for (int i = 0; i < 3; i++) begin
      bucket b = new;
      b.tag = 5 + i;
      by_int[i] = b;
      rows.push_back(b);
    end
    for (int i = 0; i < 3; i++) begin
      h = by_int.exists(i) ? by_int[i] : null;
      $display("int %0d %0d", h.tag, h == by_int[i]);
      h = (i > 0) ? rows[i] : rows[0];
      $display("row %0d", h.tag);
    end
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        ["int 5 1", "row 5", "int 6 1", "row 6", "int 7 1", "row 7"]
    );
}
