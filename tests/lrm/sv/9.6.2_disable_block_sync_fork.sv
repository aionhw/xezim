// top: dsync
// §9.6.2: a `disable` of a named block must also terminate a `fork..join_none`
// child spawned inside that block in the same synchronous block, even though
// neither the `fork..join_none` nor a plain `disable` is itself a suspend
// point for the enclosing process.
module dsync;
  int child_done = 0;
  initial begin
    begin : fnb
      fork
        begin #5 child_done = 1; end
      join_none
      disable fnb;
    end
    #10;
    $display("T|9.6.2d|child_done=%0d", child_done);
    $finish;
  end
endmodule