// The loop shape in a class method: a fixed array and a queue of unpacked
// structs are class properties, the queue is filled with push_back of elements
// of the array, and a loop assigns one array element from one of two queue
// elements chosen by a conditional. Self-checking, expected value by hand.
typedef struct {
  int x;
  int y;
  int v[3];
} rec_t;

class widget;
  rec_t base_a, base_b;
  rec_t arr[4];
  rec_t q[$];
  int hits;

  function new();
    base_a.x = 1;  base_a.y = 2;
    base_b.x = 10; base_b.y = 20;
    arr[0].x = 100; arr[1].x = 200; arr[2].x = 300; arr[3].x = 400;
    q.push_back(base_a);
    q.push_back(base_b);
    q.push_back(arr[0]);   // q[2].x == 100
    q.push_back(arr[1]);   // q[3].x == 200
  endfunction

  function void run(int iters);
    for (int i = 0; i < iters; i++) begin
      arr[i % 4] = (i[0]) ? q[2] : q[3];
      hits += arr[i % 4].x;
    end
  endfunction
endclass

module top;
  widget w;
  initial begin
    w = new();
    w.run(100);
    // odd i stores q[2] (x = 100), even i stores q[3] (x = 200): 50*100 + 50*200
    if (w.hits === 15000) $display("PASS loop in a method: hits=%0d", w.hits);
    else $display("FAIL loop in a method: hits=%0d, expected 15000", w.hits);
    $finish;
  end
endmodule
