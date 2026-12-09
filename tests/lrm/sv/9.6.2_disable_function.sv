// top: dis_fn
// §9.6.2: `disable <function_name>` is illegal — a function cannot be
// disabled, only a task or a named block can.
module dis_fn;
  function automatic int add(input int x); return x + 1; endfunction
  initial begin
    disable add;
    $display("T|not_here");
  end
endmodule