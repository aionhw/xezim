module caller_info_test;
  import "DPI-C" context function int where_f(input int v);
  import "DPI-C" context task where_task(input int v);
  import "DPI-C" context function int inner(input int v);
  import "DPI-C" context function int outer(input int v);
  int r;
  initial begin
    r = where_f(1);
    where_task(2);
    r = outer(
          inner(3));
    $display("T|done r=%0d", r);
  end
endmodule
