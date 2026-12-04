// §6.16, §7.9.4-§7.9.7: a `string` local of a compiled class method keeps its
// whole text when another subroutine declares a non-string local of the same
// name: first()/next()/last()/prev() write each key back whole, and other
// stores into it keep their text. Expected values are the reference simulator's.
class factory;
  function void touch();
    int id; int k; int s;
    id = 7; k = 1; s = 2;
    $display("T|factory %0d", id + k + s);
  endfunction
endclass

class server;
  int aa[string];
  string out;
  function void forward();
    string id;
    int cnt, guard;
    for (int f = aa.first(id); f != 0 && guard < 16; f = aa.next(id)) begin
      guard++;
      cnt = aa[id];
      $sformat(out, "[%s] %0d", id, cnt);
      $display("T|fwd %s", out);
    end
  endfunction
  function void backward();
    string id;
    int n;
    if (aa.last(id)) do begin
      n++;
      $display("T|bwd [%s] %0d", id, aa[id]);
    end while (aa.prev(id) && n < 8);
  endfunction
  function void each();
    foreach (aa[k]) $display("T|each [%s] %0d", k, aa[k]);
  endfunction
  function void grow();
    string s;
    s = "ab";
    for (int i = 0; i < 3; i++) begin
      s = {s, "cdef"};
      $display("T|grow [%s] %0d", s, s.len());
    end
  endfunction
endclass

module top;
  factory fa = new();
  server s = new();
  initial begin
    s.aa["PRINT_TOPOLOGY"] = 2;
    s.aa["svuvm_error_probe"] = 17;
    s.aa["UnknownTypeName"] = 1;
    s.aa["main"] = 88;
    s.aa["OBJTN"] = 5;
    fa.touch();
    s.forward();
    s.backward();
    s.each();
    s.grow();
    $finish;
  end
endmodule
