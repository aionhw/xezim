// IEEE 1800-2023 §7.4.1, §7.4.5, §6.19: an element of a multidimensional
// packed array of an enum is the whole enum, read and written like an element
// of the same array of a vector typedef or a packed struct.
module top;
  typedef enum logic [1:0] {V, C, S, P} f_t;
  typedef logic [1:0] v2_t;
  typedef struct packed { logic a; logic b; } s2_t;
  f_t [3:0][1:0] wall;
  v2_t [3:0][1:0] vw;
  s2_t [3:0][1:0] sw;
  f_t [1:0][1:0][1:0] w3;
  f_t c;
  int k, errors;
  class holder;
    f_t [3:0][1:0] pw;
    function int rd(int i, int j); return pw[i][j]; endfunction
    function void wr(int i, int j, f_t v); pw[i][j] = v; endfunction
    function int loc(int i, int j);
      f_t [3:0][1:0] l;
      l = 16'b11_10_01_00_11_10_01_00;
      l[3][0] = P;
      return l[i][j] * 16 + l[3][0];
    endfunction
  endclass
  function automatic int frd(int i, int j); return wall[i][j]; endfunction
  holder h;
  always @(k) c = wall[k][1];
  task automatic check(string what, logic [31:0] got, logic [31:0] exp);
    if (got === exp) $display("T|PASS|%s", what);
    else begin
      $display("T|FAIL|%s got %h expected %h", what, got, exp);
      errors++;
    end
  endtask
  initial begin
    wall = 16'b11_10_01_00_11_10_01_00;
    vw = wall;
    sw = wall;
    w3 = 16'hE4E4;
    for (int i = 0; i < 4; i++)
      for (int j = 0; j < 2; j++) begin
        check($sformatf("enum element [%0d][%0d]", i, j), wall[i][j], (i % 2) * 2 + j);
        check($sformatf("vector element [%0d][%0d]", i, j), vw[i][j], (i % 2) * 2 + j);
        check($sformatf("struct element [%0d][%0d]", i, j), sw[i][j], (i % 2) * 2 + j);
      end
    check("three dimensions [0][0][0]", w3[0][0][0], 0);
    check("three dimensions [0][1][1]", w3[0][1][1], 3);
    check("three dimensions [1][0][1]", w3[1][0][1], 1);
    check("three dimensions [1][1][0]", w3[1][1][0], 2);
    check("$bits of a row", $bits(wall[1]), 4);
    check("$bits of an element", $bits(wall[1][0]), 2);
    check("$bits of a 3-D row", $bits(w3[1]), 8);
    check("$bits of a 3-D sub-row", $bits(w3[1][0]), 4);
    check("bit select of an element", wall[1][0][1], 1);
    check("part select of an element", wall[3][1][1:0], 3);
    check("row", wall[2], 4'b0100);
    wall[2][1] = S;
    wall[0][0] = P;
    vw[2][1] = 2'd2;
    sw[2][1] = 2'd2;
    check("element writes", wall, 16'he8e7);
    check("vector element write", vw, 16'he8e4);
    check("struct element write", sw, 16'he8e4);
    wall[1] = {C, S};
    check("row write", wall, 16'he867);
    check("row write, element [1][1]", wall[1][1], 1);
    check("row write, element [1][0]", wall[1][0], 2);
    wall[3][0][1] = 1'b0;
    check("bit write into an element", wall, 16'hc867);
    w3[1][0][1] = V;
    w3[0][1][0] = P;
    check("3-D element writes", w3, 16'he0f4);
    c = wall[2][1];
    check("element into an enum variable", c, 2);
    check("function", frd(2, 1) * 16 + frd(1, 0), 16'h22);
    k = 2;
    #1 check("always block", c, 2);
    h = new;
    h.pw = 16'b11_10_01_00_11_10_01_00;
    check("method read", h.rd(1, 0) * 16 + h.rd(3, 1), 16'h23);
    h.wr(1, 0, P);
    check("method write", h.pw, 16'he4f4);
    check("method local", h.loc(2, 0), 3);
    check("element name", wall[2][1].name() == "S" && wall[3][1].name() == "P", 1);
    $display("T|SUMMARY|%0d", errors);
  end
endmodule
