// Resolve a class-scoped typedef through an alias of a specialization.
module top;

  class payload;
    int data;
    function new(string n = "payload", int p = 0);
      data = 0;
    endfunction
  endclass

  class constructor_proxy #(type C = payload);
    static function C create(string name, int parent = 0);
      C obj = new(name, parent);
      return obj;
    endfunction
  endclass

  class base_seq #(type T = payload);
    typedef constructor_proxy #(base_seq #(T)) type_id;
    T item;
    int parent;
    function new(string n = "base_seq", int p = 0);
      item = null;
      parent = p;
    endfunction
    function string get_name();
      return "base_seq";
    endfunction
  endclass

  typedef base_seq #(payload) my_sqr;

  initial begin
    automatic my_sqr s;
    s = my_sqr::type_id::create(.parent(37), .name("sqr"));
    if (s == null || s.parent != 37) begin
      $display("TEST_FAIL: typedef did not resolve to the declared static method");
    end else begin
      $display("TEST_PASS");
    end
    $finish;
  end

endmodule
