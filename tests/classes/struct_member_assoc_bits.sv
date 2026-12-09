// §20.6.2, §11.4.14 (#1714): `$bits` and streaming of a collection member of
// an object's struct property size and order it by its current contents.
typedef struct { int aa[int]; byte q[$]; } s_t;
class C;
  s_t st;
endclass
module top;
  int fails = 0;
  task check(string label, bit ok);
    if (ok) $display("T|PASS|%s", label);
    else begin fails++; $display("T|FAIL|%s", label); end
  endtask
  initial begin
    C c = new;
    bit [95:0] v;
    bit [15:0] w;
    check("empty associative member", $bits(c.st.aa) == 0);
    c.st.aa[1] = 32'h11; c.st.aa[2] = 32'h22; c.st.aa[5] = 32'h33;
    c.st.q.push_back(8'hAB); c.st.q.push_back(8'hCD);
    check("associative member bits", $bits(c.st.aa) == 96);
    v = {>>{c.st.aa}};
    check("associative member stream", v == 96'h00000011_00000022_00000033);
    check("queue member bits", $bits(c.st.q) == 16);
    w = {>>{c.st.q}};
    check("queue member stream", w == 16'hABCD);
    $display("T|SUMMARY|%0d", fails);
  end
endmodule
