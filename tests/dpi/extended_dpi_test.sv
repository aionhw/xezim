module extended_dpi_test;
  import "DPI-C" function longint add64(input longint a, input longint b);
  import "DPI-C" function real scale(input real a, input real b);
  import "DPI-C" function void bump(inout int x);
  import "DPI-C" function void split(input int a, input int b, output int s);
  import "DPI-C" function chandle make_handle(input int x);
  import "DPI-C" function int use_handle(input chandle h);
  import "DPI-C" function string greet(input string s);

  // §6.14, §11.4.11: an even, nonzero handle must survive method warmup.
  class holder;
    chandle entries[int];
  endclass
  class lookup;
    holder table_data;
    function bit missing(); return table_data.entries[0] == null; endfunction
    function chandle pick(int i);
      return i ? table_data.entries[0] : table_data.entries[1];
    endfunction
  endclass
  lookup reader;
  chandle even_handle;
  int failures;
  int x;
  int s;
  longint l;
  real r;
  chandle h;
  int hv;
  string gs;

  initial begin
    reader = new;
    reader.table_data = new;
    even_handle = make_handle(8);
    reader.table_data.entries[0] = even_handle;
    reader.table_data.entries[1] = null;
    repeat (64)
      if (reader.missing() || reader.pick(1) != even_handle) failures++;
    x = 10;
    bump(x);
    split(3, 4, s);
    l = add64(64'd5, 64'd6000000000);
    r = scale(1.5, 2.0);
    h = make_handle(7);
    hv = use_handle(h);
    gs = greet("dpi");

    $display("DPI_EXT x=%0d s=%0d l=%0d r=%0f hv=%0d gs=%s", x, s, l, r, hv, gs);
    if ((failures == 0) && (x == 11) && (s == 7) && (l == 64'd6000000005) && (hv == 21) && (gs == "hello_dpi")) begin
      $display("TEST_PASS");
    end else begin
      $display("TEST_FAIL");
    end
    $finish;
  end
endmodule
