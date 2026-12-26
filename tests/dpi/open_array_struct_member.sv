module open_array_struct_member;
  import "DPI-C" function int oa_inspect_write_inout(
    input string tag,
    inout int arr[],
    input int exp_dims,
    input int exp_bytes,
    input int exp_left,
    input int exp_right,
    input int exp_size,
    input int exp_first,
    input int exp_last
  );
  import "DPI-C" function int oa_check_in(
    input string tag,
    input int arr[],
    input int exp_bytes,
    input int exp_left,
    input int exp_right,
    input int exp_first,
    input int exp_last
  );
  typedef struct { int a[3]; } payload;
  payload rows[2], q[$];
  class C;
    payload st;
  endclass
  initial begin
    C c1 = new();
    int ok = 1;
    // §35.5.6.1 (#2816): the open array is a field of the selected struct.
    c1.st.a = '{3, 4, 5};
    ok &= oa_inspect_write_inout("struct", c1.st.a, 1, 12, 0, 2, 3, 3, 5);
    if (c1.st.a[1] != 101) ok = 0;
    rows[1].a = '{6, 7, 8};
    ok &= oa_check_in("row", rows[1].a, 12, 0, 2, 6, 8);
    q.push_back(rows[1]);
    ok &= oa_check_in("queue", q[0].a, 12, 0, 2, 6, 8);
    if (ok) $display("TEST_PASS");
    else $display("TEST_FAIL");
    $finish;
  end
endmodule
