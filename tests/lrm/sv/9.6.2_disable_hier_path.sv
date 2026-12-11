// top: dhier
// §9.6.2: a multi-segment hierarchical `disable p2.outer.inner;` must
// terminate the block `inner` inside p2's process, not a same-named block
// `inner` in a sibling process p1.
module dhier;
  int p1_done = 0, p2_done = 0;
  initial begin : p1
    begin : outer
      begin : inner
        #5 p1_done = 1;
      end
    end
    #50 $display("T|9.6.2e|p1_done=%0d p2_done=%0d", p1_done, p2_done);
  end
  initial begin : p2
    begin : outer
      begin : inner
        #5 p2_done = 1;
      end
    end
    #50;
  end
  initial begin
    #2 disable p2.outer.inner;
  end
endmodule