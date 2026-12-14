// top: dis_var
// §9.6.2: `disable <variable_name>` is illegal — a variable is not a task or
// a named block and cannot be disabled.
module dis_var;
  int counter = 0;
  initial begin
    disable counter;
    $display("T|not_here");
  end
endmodule