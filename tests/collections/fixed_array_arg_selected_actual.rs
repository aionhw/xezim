//! IEEE 1800-2017 §13.5.1, §7.5, §7.8, §7.10: a fixed-size unpacked
//! array passed by value whose actual is reached through an element
//! select — a queue, dynamic-array or associative-array element, or a
//! fixed-array member of a struct element — gives the callee a copy of
//! that array. The callee read all zeros (direct element reads and
//! scalar arguments were correct), and an `inout` formal wrote the
//! zeros back over the caller's element.

use xezim::simulate;

#[test]
fn fixed_array_argument_from_a_selected_element() {
    let src = r#"
module top;
  typedef struct { int taken[4]; int n; } op_t;
  function automatic int first_of(int arr[4]);
    return arr[0] * 100 + arr[3];
  endfunction
  function automatic int sum2(int arr[2][2]);
    return arr[0][0] * 1000 + arr[0][1] * 100 + arr[1][0] * 10 + arr[1][1];
  endfunction
  task automatic bump(inout int arr[4]);
    arr[0] = arr[0] + 1;
  endtask
  task automatic fill(output int arr[4]);
    arr[0] = 99;
    arr[3] = 77;
  endtask
  int mq[$][4];
  initial begin
    int q[$][4];
    int dyn[][4];
    int assoc[int][4];
    op_t ops[$];
    op_t plain_op;
    int plain[4];
    int m2[2][2][2];
    int desc_q[$][3:0];
    plain = '{24, 1, 2, 7};
    q.push_back(plain);
    mq.push_back(plain);
    dyn = new[1];
    dyn[0] = plain;
    assoc[5] = plain;
    plain_op.taken = plain;
    plain_op.n = 3;
    ops.push_back(plain_op);
    m2[1] = '{'{5, 6}, '{7, 8}};
    desc_q.push_back('{5, 6, 7, 8});
    // Plain and scalar controls, then each selected form.
    $display("T|%0d %0d %0d %0d %0d %0d %0d %0d %0d",
             first_of(plain), q[0][0], first_of(q[0]), first_of(mq[0]),
             first_of(dyn[0]), first_of(assoc[5]), first_of(plain_op.taken),
             first_of(ops[0].taken), sum2(m2[1]));
    // §7.6: elements pair left to right in declared order, so the
    // descending actual's leftmost element binds the formal's first.
    $display("T|%0d", first_of(desc_q[0]));
    bump(q[0]);
    bump(ops[0].taken);
    fill(dyn[0]);
    $display("T|%0d %0d %0d %0d", q[0][0], ops[0].taken[0], dyn[0][0],
             dyn[0][3]);
    // A side-effecting selector is evaluated once, in the caller.
    begin
      int i;
      q.push_back('{20, 0, 0, 3});
      i = 1;
      $display("T|%0d %0d", first_of(q[i++]), i);
    end
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("simulate");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    assert_eq!(
        lines,
        [
            "2407 24 2407 2407 2407 2407 2407 2407 5678",
            "508",
            "25 25 99 77",
            "2003 2"
        ]
    );
}

#[test]
fn reject_a_partial_selected_row() {
    let src = r#"
module top;
  int q[$][4];
  task automatic setval(inout int a[2]); a[0]=9; endtask
  initial begin
    int row[4] = '{1,2,3,4};
    q.push_back(row);
    setval(q[0]);
  end
endmodule
"#;
    let err = simulate(src, 100).err().expect("reject unequal row lengths");
    assert!(err.contains("incompatible"), "{err}");
}
