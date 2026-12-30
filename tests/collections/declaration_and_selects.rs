use xezim::simulate;

/// IEEE 1800-2023 §6.18 (#3054).
#[test]
fn typedef_rows_remain_arrays() {
    let result = simulate(r#"
module top;
  typedef int row_t [2];
  function automatic int from_queue(int k);
    row_t q [$];
    q.push_back('{0, k});
    return q[0][1];
  endfunction
  function automatic int from_dynamic(int k);
    row_t d [];
    d = new[1];
    d[0][1] = k;
    return d[0][1];
  endfunction
  function automatic int no_typedef(int k);
    int q [$][2];
    q.push_back('{0, k});
    return q[0][1];
  endfunction
  int bad_q, bad_d, bad_n, first;
  initial begin
    for (int k = 1; k <= 100; k++) begin
      if (from_queue(k) != k) begin bad_q++; if (first == 0) first = k; end
      if (from_dynamic(k) != k) bad_d++;
      if (no_typedef(k) != k) bad_n++;
    end
    $display("queue %0d wrong (first in call %0d), dynamic array %0d wrong, no typedef %0d wrong", bad_q, first, bad_d, bad_n);
  end
endmodule
"#, 2000).expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(
        lines,
        ["queue 0 wrong (first in call 0), dynamic array 0 wrong, no typedef 0 wrong"]
    );
}
