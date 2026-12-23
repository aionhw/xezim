// §9.4.3, §4.4.2: a `wait` on a class property resumes in the Active region
// in which another process writes the property, before the NBA region, also
// when the write is a compiled class-method store and the writer was woken by
// a clock edge (aionhw/xezim#2444: UVM's `item_done` / `wait_for_item_done`).
class sqr;
  int id = -1;
  int id2 = -1;
  int calls;
  // A bare setter (compiled to the fast setter accessor).
  function void set_id(int v);
    id = v;
  endfunction
  // A general body (compiled `StoreClassMember`).
  function void item_done(int v);
    calls++;
    id2 = v;
  endfunction
  task wait_id(int v);
    id = -1;
    wait (id == v);
  endtask
  task wait_id2(int v);
    id2 = -1;
    wait (id2 == v);
  endtask
endclass

module top;
  bit clk;
  always #5 clk = !clk;
  sqr s = new;
  int woke = -1, woke2 = -1, nba = -1;
  int bad = 0;
  initial begin
    for (int i = 0; i < 64; i++) begin
      fork
        begin s.wait_id(i); woke = i; end
        begin s.wait_id2(i); woke2 = i; end
        begin
          @(posedge clk);
          s.set_id(i);
          s.item_done(i);
          nba <= i;
          @(nba);
          if (woke != i || woke2 != i) begin
            if (bad < 4)
              $display("FAIL %0d at %0t: woke=%0d woke2=%0d after the NBA region", i, $time, woke, woke2);
            bad++;
          end
        end
      join
    end
    if (bad == 0) $display("PASS");
    $finish;
  end
endmodule
