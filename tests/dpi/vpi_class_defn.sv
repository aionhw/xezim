class inspected_c;
  parameter int P = 1;                  // §8.25: class-body parameter is local (vpiLocalParam == 1)
  function :final int f(); return P; endfunction // §8.20: non-virtual final method (vpiVirtual == 0)
  virtual function int g(); return 2; endfunction
  task :final t(); endtask
endclass
module top;
  inspected_c h = new;
  initial $display("f=%0d", h.f());
endmodule